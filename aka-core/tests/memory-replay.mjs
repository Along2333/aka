import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { openCore } from '../hosts/electron.cjs';

const target = resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'));
const exe = join(target, 'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');

// Capture the model's input separately from recall. A new session for each question
// prevents a previous turn or the scripted answer from supplying the evidence.
export async function replay(documents, questions) {
  const scratch = join(import.meta.dirname, '../../scratch');
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(join(scratch, 'memory-replay-'));
  const requests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    requests.push(JSON.parse(Buffer.concat(chunks)).messages);
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: 'ok' }, finish_reason: 'stop' }] }));
  });
  let core;
  try {
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    core = openCore(exe, root, {
      url: 'http://127.0.0.1:' + server.address().port + '/chat/completions', name: 'fixture',
    });
    await core.call({ op: 'write', revision: 0, documents });
    const snapshot = await core.snapshot();
    const stored = new Map(snapshot.documents.map(d => [d.key, d.text]));
    assert.equal(stored.size, documents.length);
    assert.ok(documents.every(d => stored.get(d.key) === d.text), 'document round trip failed');

    const results = [];
    for (const [i, text] of questions.entries()) {
      const { memories, notes = [] } = await core.call({ op: 'memory', action: 'recall', query: text });
      const session = 'case-' + i;
      const { turns } = await core.call({ op: 'history', session });
      assert.equal(turns.length, 0);
      await core.call({ op: 'chat', session, text });
      const messages = requests.at(-1);
      const user = text.replace(/^\[空间与体感感知: .*\]\n/, '');
      const lastUser = [...messages].reverse().find(m => m.role === 'user');
      const content = typeof lastUser?.content === 'string' ? lastUser.content : '';
      assert.ok(content === user || content.endsWith('\n' + user), 'missing user input');
      if (text !== user) assert.ok(content.startsWith('<desktop_observation>'));
      const system = messages.find(m => m.role === 'system')?.content || '';
      const data = /<memory_context>\n([\s\S]*?)\n<\/memory_context>/.exec(system);
      results.push({ memories: [...memories, ...notes], context: data ? JSON.parse(data[1]) : {}, requests: requests.length });
      requests.length = 0;
    }
    return results;
  } finally {
    server.closeAllConnections();
    server.close();
    if (core) await core.close();
    rmSync(root, { recursive: true, force: true, maxRetries: 2 });
  }
}
