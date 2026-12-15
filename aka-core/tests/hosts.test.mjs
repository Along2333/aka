import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { randomUUID } from 'node:crypto';
import { openCore } from '../hosts/electron.cjs';

const target = resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'));
const exe = join(target, 'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');

function directory(t) {
  const scratch = join(import.meta.dirname, '../../scratch');
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(join(scratch, 'aka-host-'));
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 2 }));
  return root;
}

test('daily archive text survives SQLite, JSON export and a fresh store', async t => {
  const root = directory(t);
  const now = '2020-01-01T00:00:00.000Z';
  const plan = { id: 'i1', summary: '散步', kind: 'shared', status: 'active', createdAt: now, updatedAt: now };
  const originalId = randomUUID(), successor = randomUUID();
  const fields = { verification: 'unverified', kind: 'conversation', recordedAt: '2020-01-01T00:00:00.000Z' };
  const fixture = {
    'workspace/CONSTITUTION.md': '\uFEFF测试人格 🌙\r\n',
    'workspace/PARTNER.md': '测试伙伴',
    'prompts/ORIENTATION.md': 'test',
    'workspace/ueca/schema-version.json': '{"version":1}\n',
    ['workspace/ueca/events/' + originalId + '.json']: JSON.stringify({
      ...fields, id: originalId, summary: '周五散步', relatedGoalIds: [plan.id],
    }),
    ['workspace/ueca/events/' + successor + '.json']: JSON.stringify({
      ...fields, id: successor, supersedes: originalId, summary: '周六散步',
      recordedAt: '2021-01-01T00:00:00.000Z',
    }),
    'intentions.json': JSON.stringify({ next: 2, intentions: [plan] }),
  };
  const documents = Object.entries(fixture).map(([key, text]) => ({ key, text }));
  const original = openCore(exe, join(root, 'original'));
  const exported = join(root, 'snapshot.json');
  try {
    await original.call({ op: 'write', revision: 0, documents });
    writeFileSync(exported, JSON.stringify(await original.snapshot()));
  } finally {
    assert.equal(await original.close(), 0);
  }
  const restored = openCore(exe, join(root, 'restored'));
  try {
    const saved = JSON.parse(readFileSync(exported, 'utf8'));
    await restored.call({ op: 'write', revision: 0, documents: saved.documents });
    const copy = await restored.snapshot();
    assert.deepEqual(Object.fromEntries(copy.documents.map(d => [d.key, d.text])), fixture);
    const result = await restored.call({ op: 'memory', action: 'recall', query: '散步' });
    assert.deepEqual(result.memories.map(m => m.id), [successor]);
    await restored.call({ op: 'memory', action: 'update', id: plan.id, status: 'paused', note: '雨天' });
    const roundTrip = join(root, 'result.json');
    writeFileSync(roundTrip, (await restored.snapshot()).documents.find(d => d.key === 'intentions.json').text);
    const [returned] = JSON.parse(readFileSync(roundTrip, 'utf8')).intentions;
    assert.equal(returned.id, plan.id);
    assert.equal(returned.status, 'paused');
    assert.equal(returned.note, '雨天');
  } finally {
    assert.equal(await restored.close(), 0);
  }
});

test('parallel requests retain their IDs and a stale write cannot replace a newer page', async t => {
  const client = openCore(exe, directory(t));
  const documents = Array.from({ length: 512 }, (_, i) => ({
    key: 'workspace/' + String(i).padStart(4, '0') + '.txt', text: '测试' + i,
  }));
  try {
    const write = { op: 'write', revision: 0, documents };
    const [saved, , snapshot] = await Promise.all([
      client.call(write), assert.rejects(client.call(write), /revision_conflict/), client.snapshot(),
    ]);
    assert.equal(snapshot.revision, saved.revision);
    assert.deepEqual(snapshot.documents, documents);
  } finally {
    assert.equal(await client.close(), 0);
  }
  await assert.rejects(client.snapshot(), /core_closed/);
});

test('missing binary rejects pending requests and releases the host', async t => {
  const root = directory(t);
  const client = openCore(join(root, 'missing'), root);
  await assert.rejects(client.snapshot(), /core_unavailable|pipe_closed/);
  await client.close();
});
