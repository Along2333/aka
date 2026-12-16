import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { setImmediate } from 'node:timers/promises';
import { openCore } from '../hosts/electron.cjs';

const target = resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'));
const exe = join(target, 'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');
const chat = (text, session = 'a') => ({ op: 'chat', session, text });
const history = (client, session = 'a') => client.call({ op: 'history', session });
const stream = text => ({ ...chat(text), stream: true });
const delta = content => 'data: ' + JSON.stringify({ choices: [{ delta: { content } }] }) + '\r\n\r\n';

function answer(response, content) {
  response.setHeader('Content-Type', 'application/json');
  response.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content }, finish_reason: 'stop' }] }));
}

async function fixture(t, respond) {
  const scratch = join(import.meta.dirname, '../../scratch');
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(join(scratch, 'dialogue-'));
  const requests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks));
    requests.push({ body, auth: req.headers.authorization, url: req.url, method: req.method });
    await respond(res, body, requests.length);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const model = { url: 'http://127.0.0.1:' + server.address().port + '/api/chat/completions',
    name: 'fixture', apiKey: crypto.randomUUID(), prompt: 'Sample companion.' };
  const clients = [];
  const open = (settings = model) => {
    const client = openCore(exe, root, settings);
    clients.push(client);
    return client;
  };
  t.after(async () => {
    server.closeAllConnections();
    server.close();
    await Promise.all(clients.map(c => c.close()));
    rmSync(root, { recursive: true, force: true, maxRetries: 2 });
  });
  return { root, open, model, requests };
}

test('FIFO turns use the preceding completed reply and survive a host restart outside Memory', async t => {
  const { open, root, requests, model } = await fixture(t, (res, _, n) => answer(res, '回答' + n));
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [{ key: 'workspace/secret.md', text: 'private' }] });
  const results = await Promise.all([client.call(chat('一')), client.call(chat('二'))]);
  assert.deepEqual(results.map(r => r.reply), ['回答1', '回答2']);
  const system = requests[1].body.messages[0].content;
  assert.ok(system.startsWith(model.prompt));
  assert.ok(system.includes('"memory"'));
  assert.deepEqual(requests[1], {
    method: 'POST', url: '/api/chat/completions', auth: 'Bearer ' + model.apiKey,
    body: { model: model.name, stream: false, messages: [
      { role: 'system', content: system }, { role: 'user', content: '一' },
      { role: 'assistant', content: '回答1' }, { role: 'user', content: '二' },
    ] },
  });
  assert.equal(await client.close(), 0);
  const next = open();
  assert.equal((await history(next)).turns.length, 2);
  assert.equal((await history(next, 'b')).turns.length, 0);
  await next.call({ op: 'desktop', session: 'a', text: 'pet tapped' });
  assert.equal(requests[2].body.messages.length, 6);
  assert.deepEqual(requests[2].body.messages.at(-1), {
    role: 'user', name: 'desktop_event', content: '{"observation":"pet tapped"}',
  });
  assert.equal((await history(next)).turns.at(-1).source, 'desktop');
  assert.deepEqual((await next.snapshot()).documents, [{ key: 'workspace/secret.md', text: 'private' }]);
  assert.equal(readFileSync(join(root, 'dialogue.sqlite3')).includes(model.apiKey), false);
  assert.equal(readFileSync(join(root, 'aka.sqlite3')).includes('pet tapped'), false);
  await assert.rejects(next.call({ op: 'clear', session: 'a', revision: 1 }), /session_conflict/);
  await next.call({ op: 'clear', session: 'a', revision: 3 });
  assert.deepEqual((await history(next)).turns, []);
});

test('SSE split inside UTF-8 only forwards visible deltas and commits after DONE', async t => {
  const resume = Promise.withResolvers();
  const seen = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write(': keepalive\n\ndata: {"choices":[{"delta":{"reasoning_content":"hidden"}}]}\n\n');
    const first = Buffer.from(delta('早'));
    const cut = first.indexOf('早') + 1;
    res.write(first.subarray(0, cut));
    await setImmediate();
    res.write(first.subarray(cut));
    await resume.promise;
    res.end(delta('安🌙') + 'data: [DONE]\n\n');
  });
  const client = open();
  const parts = [];
  const reply = client.call(stream('你好'), { onDelta(part) { parts.push(part); seen.resolve(); } });
  await seen.promise;
  assert.deepEqual((await history(client)).turns, []);
  resume.resolve();
  assert.equal((await reply).reply, '早安🌙');
  assert.deepEqual(parts, ['早', '安🌙']);
  assert.equal((await history(client)).turns[0].reply, '早安🌙');
});

test('cancel active and queued turns without blocking controls or poisoning history', async t => {
  const started = Promise.withResolvers();
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n === 1) started.resolve();
    else answer(res, 'recovered');
  });
  const client = open();
  const a = new AbortController(), b = new AbortController();
  const active = assert.rejects(client.call(chat('waiting'), { signal: a.signal }), /cancelled/);
  await started.promise;
  const queued = assert.rejects(client.call(chat('queued'), { signal: b.signal }), /cancelled/);
  const state = await client.call({ op: 'runtime' });
  assert.equal(state.queued, 1);
  assert.equal((await client.call({ op: 'status' })).count, 0);
  await assert.rejects(client.call({ op: 'clear', session: 'a', revision: 0 }), /session_busy/);
  b.abort();
  await queued;
  a.abort();
  await active;
  assert.equal((await client.call(chat('retry'))).reply, 'recovered');
  assert.equal(requests.length, 2);
  assert.equal(requests[1].body.messages.length, 2);
});

test('stream truncation, rejected requests and bad JSON leave no partial history', async t => {
  const { open } = await fixture(t, (res, _, n) => {
    if (n === 1) res.writeHead(200, { 'Content-Type': 'text/event-stream' }).end(delta('partial'));
    else if (n === 2) res.writeHead(401).end('sensitive detail');
    else if (n === 3) res.writeHead(429).end();
    else if (n === 4) res.writeHead(302, { Location: '/must-not-follow' }).end();
    else if (n === 5) res.end('{');
    else answer(res, 'complete');
  });
  const client = open();
  for (const message of ['incomplete_model_response', 'model_auth_failed', 'model_rate_limited',
    'model_request_rejected', 'invalid_model_response']) {
    await assert.rejects(client.call(stream('hello')), { message });
  }
  assert.deepEqual((await history(client)).turns, []);
  assert.equal((await client.call(chat('again'))).reply, 'complete');
});

test('another process cannot resurrect cleared history with a late reply', async t => {
  const started = Promise.withResolvers(), resume = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    started.resolve();
    await resume.promise;
    answer(res, 'late');
  });
  const a = open(), b = open();
  const late = assert.rejects(a.call(chat('hello')), /session_conflict/);
  await started.promise;
  await b.call({ op: 'clear', session: 'a', revision: 0 });
  resume.resolve();
  await late;
  assert.deepEqual((await history(a)).turns, []);
});

test('missing configuration keeps Memory available and never sends input', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'unexpected'));
  const client = open({});
  assert.equal((await client.call({ op: 'runtime' })).configured, false);
  await assert.rejects(client.call(chat('hello')), /model_not_configured/);
  assert.equal((await client.snapshot()).revision, 0);
  assert.equal(requests.length, 0);
});

test('terminal accepts plain text and uses its own session without a desktop host', async t => {
  const { root, model, requests } = await fixture(t, (res, body) => answer(res, body.messages.at(-1).content + '！'));
  const child = spawn(exe, ['--data-dir', root, '--chat'], {
    cwd: root, windowsHide: true, env: { ...process.env, AKA_MODEL_URL: model.url,
      AKA_MODEL: model.name, AKA_API_KEY: '', AKA_SYSTEM_PROMPT: '' },
  });
  const output = [];
  child.stdout.on('data', b => output.push(b));
  const closed = once(child, 'close');
  child.stdin.end('你好\n早安\n');
  assert.equal((await closed)[0], 0);
  assert.equal(Buffer.concat(output).toString().replaceAll('\r', ''), '你好！\n早安！\n');
  assert.equal(requests[1].body.messages[2].content, '你好！');
  assert.equal(requests[0].auth, undefined);
});

const memory = (client, action, props = {}) => client.call({ op: 'memory', action, ...props });
const think = client => client.call({ op: 'think', session: 'a' });
const savedContext = req => {
  const system = req.body.messages.find(m => m.role === 'system')?.content || '';
  const match = /<memory_context>\n([\s\S]*?)\n<\/memory_context>/.exec(system);
  return match ? JSON.parse(match[1]) : {};
};
const document = (key, value) => ({ key, text: typeof value === 'string' ? value : JSON.stringify(value) });

test('retrieval selects the latest applied persona, valid events and only active intentions', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2020-01-01T00:00:00.000Z';
  const event = (id, extra) => document('workspace/ueca/events/' + id + '.json', {
    id, summary: '散步 ' + id, recordedAt, verification: 'unverified', ...extra,
  });
  const plan = (id,status) => ({ id, status, createdAt: recordedAt, updatedAt: recordedAt, kind: 'shared', summary: 'plan ' + id });
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/CONSTITUTION.md', '测试性格'),
    document('workspace/PARTNER.md', '测试伙伴'),
    document('prompts/ORIENTATION.md', 'orientation'),
    document('workspace/ueca/schema-version.json', { version: 1 }),
    document('workspace/ueca/personality/version-2.json', { version: 2, text: 'old' }),
    document('workspace/ueca/personality/version-10.json', { version: 10, text: 'current' }),
    document('workspace/ueca/personality/proposal-secret.json', { text: 'private' }),
    document('intentions.json', { next: 5, intentions: [
      plan('i1','active'), plan('i2','paused'), plan('i3','done'), plan('i4','dropped'),
    ] }),
    event('past', { invalidAt: '2021-01-02T01:00:00+08:00' }),
    event('future', { validAt: '2099-01-01T00:00:00Z' }),
    event('a', {}), event('b', { supersedes: 'a', source: { userQuote: 'private' } }),
    event('c', {}), event('d', { supersedes: 'c', retracted: true }),
    event('e', {}), event('f', { conflictsWith: 'e' }), event('g', { summary: '无关' }),
  ] });
  await client.call(chat('一起散步吗？'));
  const ctx = savedContext(requests[0]);
  assert.equal(ctx.persona, '测试性格');
  assert.equal(ctx.traits, 'current');
  assert.equal(ctx.partner, '测试伙伴');
  assert.equal(ctx.orientation, 'orientation');
  assert.deepEqual(ctx.memories.map(m => m.id), ['b']);
  assert.deepEqual(ctx.intentions.map(p => p.id), ['i1']);
  assert.ok(!JSON.stringify(requests[0].body).includes('private'));
  await memory(client,'forget',{id:'f'});
  assert.deepEqual((await memory(client,'recall',{query:'散步'})).memories.map(m => m.id).sort(), ['b','e']);
  assert.equal((await memory(client,'plan',{text:'next'})).saved.id, 'i5');
});

test('correction, withdrawal and persona refresh cross processes without altering history', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open(), other = open();
  await memory(client,'persona',{text:'温柔'});
  const first = await memory(client,'remember',{text:'喜欢红茶'});
  assert.deepEqual((await memory(other,'recall',{query:'茶'})).memories.map(m => m.id),[first.saved.id]);
  await other.call(chat('红茶'));
  assert.equal(savedContext(requests[0]).memories[0].summary, '喜欢红茶');
  const correction = await memory(client,'remember',{text:'更喜欢绿茶',supersedes:first.saved.id});
  await memory(client,'persona',{text:'沉静'});
  await other.call(chat('红茶还是绿茶？','b'));
  const ctx = savedContext(requests[1]);
  assert.equal(ctx.persona, '沉静');
  assert.deepEqual(ctx.memories.map(f => f.summary), ['更喜欢绿茶']);
  await assert.rejects(memory(client,'forget',{id:first.saved.id}),/inactive_memory/);
  await memory(client,'forget',{id:correction.saved.id});
  assert.deepEqual((await memory(other,'recall',{query:'绿茶'})).memories, []);
  assert.equal((await history(other)).turns.length, 1);
  assert.equal((await other.snapshot()).documents.filter(d => d.key.includes('events/')).length, 3);
});

test('paused plans survive restart, closed plans stay closed and limits are atomic', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const plan = await memory(client,'plan',{text:'散步', kind:'shared'});
  const id = plan.saved.id;
  await memory(client,'update',{id,status:'paused',note:'下雨'});
  await client.close();
  const next = open();
  const restored = (await memory(next,'plans')).intentions[0];
  assert.equal(restored.status,'paused');
  assert.equal(restored.note,'下雨');
  for (let i=0; i<5; i++) await memory(next,'plan',{text:'task '+i});
  await assert.rejects(memory(next,'update',{id,status:'active'}),/intention_limit/);
  await memory(next,'update',{id:'i2',status:'dropped'});
  await memory(next,'update',{id,status:'active'});
  await memory(next,'update',{id,status:'done'});
  await assert.rejects(memory(next,'update',{id,status:'active'}),/intention_closed/);
  assert.equal((await memory(next,'plans')).intentions[0].status,'done');
});

test('idle decisions are bounded, optional and private, with no invented user turn', async t => {
  const actions = [
    {action:'silent'}, {action:'remember',text:'偏好绿茶'}, {action:'plan',text:'练字'},
    {action:'say',text:'一起喝杯茶吗？'}, {action:'say',text:'一起喝杯茶吗？'},
    {action:'persona',text:'overwrite'}, {action:'forget',id:'any'}, {action:'silent',extra:'private'},
  ];
  const { open, requests } = await fixture(t, (res,_,n) => answer(res, JSON.stringify(actions[n-1])));
  const client = open();
  assert.equal((await client.call({op:'runtime'})).autonomySeconds,0);
  await assert.rejects(client.call({op:'autonomy',session:'a',seconds:1}),/invalid_interval/);
  assert.equal((await think(client)).action,'silent');
  assert.equal((await think(client)).saved.verification,'inferred');
  assert.equal((await think(client)).saved.kind,'personal');
  assert.deepEqual((await history(client)).turns,[]);
  assert.equal((await think(client)).reply,'一起喝杯茶吗？');
  assert.equal((await think(client)).action,'silent');
  assert.equal(savedContext(requests[3]).intentions[0].summary,'练字');
  assert.equal(requests[4].body.messages.filter(m => m.role==='assistant').length,1);
  assert.equal((await history(client)).turns.length,1);
  for (let i=0;i<3;i++) await assert.rejects(think(client),/invalid_reflection/);
  assert.equal((await client.call({op:'status'})).revision,2);
});

test('an obsolete reflection cannot save a memory after a concurrent edit', async t => {
  const started = Promise.withResolvers(), resume = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    started.resolve();
    await resume.promise;
    answer(res, '{"action":"remember","text":"obsolete"}');
  });
  const client = open();
  const pending = assert.rejects(think(client),/revision_conflict/);
  await started.promise;
  await memory(client,'persona',{text:'new'});
  resume.resolve();
  await pending;
  assert.deepEqual((await memory(client,'recall',{query:''})).memories,[]);
});

test('a streamed lookup can expand terms and read a source without leaking requests into history', async t => {
  const { open, requests } = await fixture(t, (res, _, n) => {
    const lookup = n === 1 ? { op: 'search', query: 'fabric', relatedQueries: ['linen'] }
      : { op: 'read', path: 'workspace/craft.md', line: 1 };
    const reply = n < 3 ? JSON.stringify({ memory_request: lookup }) : '靛蓝';
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    res.end(delta(reply.slice(0, 1)) + delta(reply.slice(1)) + 'data: [DONE]\n\n');
  });
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/CONSTITUTION.md', '有耐心'),
    document('workspace/craft.md', 'linen\n选了靛蓝。'),
  ] });
  const parts = [];
  const result = await client.call(stream('我们挑了哪种布料？'), { onDelta: s => parts.push(s) });
  assert.equal(result.reply, '靛蓝');
  assert.equal(parts.join(''), result.reply);
  assert.deepEqual(savedContext(requests[0]).notes, []);
  const search = savedContext(requests[1]).lookups[0];
  assert.equal(search.notes[0].sources[0].path, 'workspace/craft.md');
  const read = savedContext(requests[2]).lookups[1];
  assert.equal(read.passages[1].summary, '选了靛蓝。');
  assert.deepEqual((await history(client)).turns.map(row => row.reply), ['靛蓝']);
});

test('repeated model reads are bounded and cannot write or open arbitrary paths', async t => {
  const { open, requests } = await fixture(t, res =>
    answer(res, JSON.stringify({ memory_request: { op: 'read', path: '../secret.md', line: 1 } })));
  const client = open();
  await memory(client, 'persona', { text: '安静' });
  const before = await client.snapshot();
  await assert.rejects(client.call(chat('查一下')), /memory_read_limit/);
  assert.equal(requests.length, 3);
  assert.equal(savedContext(requests[1]).lookups[0].error, 'source_unavailable');
  assert.deepEqual(await client.snapshot(), before);
  assert.deepEqual((await history(client)).turns, []);
});

test('dated notes retain conflicting sources, collapse copies and keep expired and operational data out', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const note = '## 2025-01-01\n山茶花';
  const docs = [
    document('workspace/log/2024-12.md', '## 2024-12-31\n山茶花'),
    document('workspace/partner/plant.md', note),
    document('workspace/handoffs/2025-01-01T00-12-00Z.md', '[23:59] [typed] user: 旧年\n[00:01] [typed] user: 新年\n[调用] 机密\n[回执] 机密'),
    document('workspace/notebook.md', '山茶花'),
    document('workspace/archive/persona/CONSTITUTION.md', '山茶花旧身份'),
    document('workspace/ueca/other.md', '山茶花内部状态'),
    document('workspace/old.md', '---\ninvalid_at: 2020-01-01T00:00:00Z\n---\n山茶花已过期'),
  ];
  await client.call({ op: 'write', revision: 0, documents: docs });
  const search = props => memory(client, 'lookup', { request: { op: 'search', ...props } });
  const { notes } = await search({ query: '山茶花' });
  assert.equal(notes.length, 1);
  assert.deepEqual(notes[0].sources.map(s => s.date).sort(), ['2024-12-31', '2025-01-01', null]);
  const dated = await search({ since: '2025-01-01', until: '2025-01-01', scope: 'partner' });
  assert.equal(dated.notes[0].sources.length, 1);
  assert.equal(dated.notes[0].sources[0].line, 2);
  await assert.rejects(search({ since: '2025-02-29' }), /invalid_date/);
  await assert.rejects(search({ relatedQueries: ['a','b','c','d'] }), /invalid_search/);
  const read = (path, line) => memory(client, 'lookup', { request: { op: 'read', path, line } });
  const handoff = await read(docs[2].key, 1);
  assert.equal(handoff.passages.length, 2);
  assert.ok(!JSON.stringify(handoff).includes('机密'));
  assert.equal(handoff.passages[0].sources[0].dateBasis, 'inferred');
  assert.notEqual(handoff.passages[0].sources[0].date, handoff.passages[1].sources[0].date);
  assert.equal((await read('workspace/old.md', 4)).error, 'source_unavailable');
  await client.call({ op: 'write', revision: 1, documents: [document(docs[1].key, '茉莉')] });
  assert.deepEqual((await search({ scope: 'partner', query: '山茶花' })).notes, []);
});

test('desktop observations and correction links remain separately searchable', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2020-01-01T00:00:00Z';
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/ueca/events/window.json', { id: 'window', recordedAt, summary: '前台窗口覆盖屏幕',
      source: { type: 'coopanion.desktop_display_changed', occurredAt: recordedAt } }),
  ] });
  assert.equal((await memory(client, 'recall', { query: '屏幕' })).memories[0].id, 'window');
  const original = (await memory(client, 'remember', { text: '下午四点见' })).saved;
  const changed = (await memory(client, 'remember', { text: '下午五点见', supersedes: original.id })).saved;
  const { chain } = await memory(client, 'lookup', { request: { op: 'chain', id: changed.id } });
  assert.deepEqual(new Set(chain.map(item => item.id)), new Set([original.id, changed.id]));
  assert.ok(!JSON.stringify(chain).includes(original.summary));
});

test('a new session receives dated preferences without replaying earlier replies or archived identity', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/partner/interaction-preferences.md', '## 2024-04-06 09:00\n请少用感叹号。\n## 2024-04-07 12:00\n先讲结论。'),
    document('workspace/archive/old/CONSTITUTION.md', '旧版身份'),
    document('workspace/credentials.txt', '保密内容'),
  ] });
  await client.call(chat('早安', 'new'));
  const ctx = savedContext(requests[0]);
  assert.deepEqual(ctx.preferences.map(p => p.summary), ['先讲结论。','请少用感叹号。']);
  assert.ok(!JSON.stringify(ctx).includes('旧版身份'));
  const result = await memory(client, 'lookup', { request: { op: 'read', path: 'workspace/credentials.txt', line: 1 } });
  assert.equal(result.error, 'source_unavailable');
});

test('desktop observation is delivered inline and is not copied to the next session history', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  await client.call(chat('[空间与体感感知: 2D位置: 任务栏]\n早安'));
  const messages = requests[0].body.messages;
  assert.ok(!messages.some(m => m.name === 'desktop_event'));
  assert.equal(
    messages.at(-1).content,
    '<desktop_observation>[空间与体感感知: 2D位置: 任务栏]</desktop_observation>\n早安'
  );
  assert.equal((await history(client)).turns[0].text, '早安');
});
test('a lone shared word in a long question needs corroboration or a narrower search', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2021-04-03T11:00:00Z';
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/outing.md', '公交车票'),
    document('workspace/ueca/events/old.json', { id: 'old', kind: 'discovery', recordedAt, summary: '窗口变化' }),
  ] });
  const query = '周末灯笼展的车票放在哪里';
  assert.deepEqual((await memory(client, 'recall', { query })).notes, []);
  const lookup = request => memory(client, 'lookup', { request: { op: 'search', ...request } });
  assert.equal((await lookup({ query, scope: 'notes' })).notes[0].summary, '公交车票');
  const range = { since: '2021-04-02', until: '2021-04-04' };
  assert.deepEqual((await lookup(range)).memories, []);
  assert.equal((await lookup({ ...range, scope: 'events' })).memories[0].id, 'old');
});

const selected = (memory, reply = '收到') => JSON.stringify({ reply, memory });
const sourceId = '42ef9023-2857-4f34-9114-063c1420c1d2';

test('A8 a selected turn survives trimming and restart without retaining ordinary turns in Memory', async t => {
  const quote = '周六一起去选蓝布';
  const record = { summary: '约定周六去布店', quote, partner: '偏爱蓝布', interest: '植物染色', pending: '先选纹样' };
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n !== 1) return answer(res, '好的');
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    res.end(delta('{"reply":') + delta(selected(record).slice(9)) + 'data: [DONE]\n\n');
  });
  const client = open(), parts = [];
  const input = { ...stream('[空间与体感感知: 任务栏]' + '\n' + quote + '，别忘了'), sourceId };
  const first = await client.call(input, { onDelta: s => parts.push(s) });
  assert.deepEqual(parts, ['收到']);
  assert.equal(first.memory.id, sourceId);
  assert.equal(first.memory.revision, 1);
  await assert.rejects(client.call(input), /source_already_recorded/);
  for (let i = 0; i < 25; i++) await client.call(chat('普通话题' + i));
  assert.equal((await history(client)).turns.length, 24);
  assert.ok(!JSON.stringify(await history(client)).includes(quote));
  await client.close();
  const next = open();
  await assert.rejects(next.call(input), /source_already_recorded/);
  const { revision, documents } = await next.snapshot();
  assert.equal(revision, 1);
  const event = JSON.parse(documents.find(d => d.key.endsWith(sourceId + '.json')).text);
  assert.equal(event.source.role, 'user');
  assert.equal(event.source.quote, quote);
  assert.equal(event.source.evidence, 'user_quote');
  assert.equal(event.source.turn, 1);
  assert.ok(!JSON.stringify(documents).includes('普通话题'));
  assert.ok(!JSON.stringify(documents).includes('任务栏'));
  for (const path of ['log/', 'handoffs/', 'partner/', 'interests/']) {
    assert.ok(documents.some(d => d.key.startsWith('workspace/' + path) && d.text.includes(sourceId)));
  }
  await next.call(chat('接着说吧', 'b'));
  const context = savedContext(requests.at(-1));
  assert.equal(context.handoffs[0].pending, record.pending);
  assert.ok(JSON.stringify(context.preferences).includes(record.partner));
  await next.call(chat('周六有什么约定？', 'b'));
  assert.equal(savedContext(requests.at(-1)).memories[0].source.quote, quote);
  await next.call({ op: 'clear', session: 'b', revision: 2 });
  assert.equal((await memory(next, 'recall', { query: quote })).memories[0].source.id, sourceId);
});

test('A9 correction and withdrawal hide linked passages, copied details, neighbors and old turns across hosts', async t => {
  const quote = '每周喝松针茶';
  const first = { summary: '周末茶会约定', quote, partner: '偏爱山野茶', pending: '找青瓷杯', interest: '采松针' };
  const second = { summary: '周末改喝乌龙', quote: '改喝乌龙', supersedes: sourceId, pending: '挑紫砂壶', partner: '现在喜欢乌龙' };
  const { open, requests } = await fixture(t, (res, _, n) => answer(res,
    n === 1 ? selected(first, '第一轮回执') : n === 2 ? selected(second, '第二轮回执') : '改成了另一种茶'));
  const client = open(), observer = open();
  await client.call({ ...chat(quote), sourceId });
  const old = (await memory(observer, 'recall', { query: quote })).memories[0];
  const path = 'workspace/log/' + old.source.occurredAt.slice(0, 7) + '.md';
  const read = (c, line) => memory(c, 'lookup', { request: { op: 'read', path, line } });
  assert.ok(JSON.stringify(await read(observer, 2)).includes(quote));
  await client.call({ op: 'write', revision: 1, documents: [
    document('workspace/PARTNER.md', first.partner + '\n保留此行'),
    document('workspace/notes.md', '旧副本 ' + first.summary),
    document('workspace/archive/old.txt', first.pending),
  ] });
  const updated = await client.call(chat('更正周末茶会约定，改喝乌龙'));
  assert.equal((await read(observer, 2)).error, 'line_unavailable');
  const nearby = JSON.stringify(await read(observer, 4));
  assert.ok(nearby.includes(second.summary) && !nearby.includes(quote));
  assert.equal((await memory(observer, 'as_of', { id: sourceId, at: old.source.occurredAt })).summary, first.summary);
  await observer.call(chat('茶会'));
  const after = JSON.stringify(requests.at(-1).body);
  for (const text of [...Object.values(first), '第一轮回执']) assert.ok(!after.includes(text), text);
  assert.ok(after.includes(second.summary) && after.includes('保留此行'));
  assert.ok(JSON.stringify(savedContext(requests.at(-1)).preferences).includes(second.partner));
  await memory(client, 'forget', { id: updated.memory.id });
  assert.equal((await read(observer, 4)).error, 'line_unavailable');
  await client.close();
  await observer.close();
  const restarted = open();
  await restarted.call(chat('茶会'));
  const final = JSON.stringify(requests.at(-1).body);
  for (const text of [...Object.values(first), second.quote, second.summary, second.pending, second.partner, '第二轮回执', '改成了另一种茶']) {
    assert.ok(!final.includes(text), text);
  }
  assert.ok(JSON.stringify(await history(restarted)).includes(quote));
  assert.equal((await memory(restarted, 'as_of', { id: sourceId, at: new Date().toISOString() })).active, false);
  assert.deepEqual((await memory(restarted, 'recall', { query: first.summary })).notes, []);
});

test('invalid quotations and a concurrent clear roll back both stores, then the same source can retry', async t => {
  const started = Promise.withResolvers(), finish = Promise.withResolvers();
  const { open } = await fixture(t, async (res, _, n) => {
    if (n === 2) { started.resolve(); await finish.promise; }
    answer(res, selected({ summary: '桌面观察', quote: n === 1 ? '伪造' : '下雪' }));
  });
  const client = open(), other = open();
  const input = { op: 'desktop', session: 'a', sourceId, text: '桌面下雪' };
  await assert.rejects(client.call(input), /invalid_memory_evidence/);
  const failed = assert.rejects(client.call(input), /session_conflict/);
  await started.promise;
  await other.call({ op: 'clear', session: 'a', revision: 0 });
  finish.resolve();
  await failed;
  assert.equal((await client.snapshot()).revision, 0);
  assert.deepEqual((await history(client)).turns, []);
  await client.call(input);
  const saved = (await memory(other, 'recall', { query: '桌面观察' })).memories[0];
  assert.equal(saved.source.evidence, 'observation');
  assert.equal(saved.source.role, 'desktop');
});

test('historical validity is local to the host and respects unresolved conflicts and expiry', async t => {
  const { open } = await fixture(t, res => answer(res,'ok'));
  const client = open();
  const at = year => year + '-02-01T00:00:00+08:00';
  const event = (id, extra) => document('workspace/ueca/events/' + id + '.json',
    { id, summary: id, recordedAt: at(2021), ...extra });
  await client.call({ op: 'write', revision: 0, documents: [
    event('early', { invalidAt: at(2024) }), event('later', { validAt: at(2022), conflictsWith: 'early', invalidAt: at(2023) }),
  ] });
  const active = async year => (await memory(client, 'as_of', { id: 'early', at: at(year) })).active;
  assert.deepEqual(await Promise.all([2020,2021,2022,2023,2024].map(active)), [false,true,false,true,false]);
  await assert.rejects(memory(client, 'lookup', { request: { op: 'as_of', id: 'early', at: at(2021) } }), /invalid_command/);
});
