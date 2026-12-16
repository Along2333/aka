import assert from 'node:assert/strict';
import { test } from 'node:test';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { resolve, join } from 'node:path';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { openCore } from '../hosts/electron.cjs';

const exe = resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'),
  'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');

const contextOf = messages => {
  const system = messages.find(m => m.role === 'system')?.content || '';
  const match = /<memory_context>\n([\s\S]*?)\n<\/memory_context>/.exec(system);
  return match ? JSON.parse(match[1]) : {};
};

function makeEvent(id, stamp, summary, extraSource = {}) {
  return {
    key: 'workspace/ueca/events/' + id + '.json',
    text: JSON.stringify({
      id,
      summary,
      recordedAt: stamp,
      verification: 'source-linked',
      source: { id, occurredAt: stamp, ...extraSource },
    }),
  };
}

test('a learning candidate needs independent evidence and loses support after withdrawal', async t => {
  const base = resolve(import.meta.dirname, '../../scratch');
  mkdirSync(base, { recursive: true });
  const dir = mkdtempSync(join(base, 'learning-'));
  let decision;
  const contexts = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const messages = JSON.parse(Buffer.concat(chunks)).messages;
    contexts.push(contextOf(messages));
    res.setHeader('content-type', 'application/json');
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: JSON.stringify(decision) }, finish_reason: 'stop' }] }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const model = { url: 'http://127.0.0.1:' + server.address().port + '/chat/completions', name: 'fixture' };
  let core = openCore(exe, dir, model);
  t.after(async () => {
    server.closeAllConnections();
    server.close();
    await core.close();
    rmSync(dir, { recursive: true, force: true, maxRetries: 2 });
  });
  const documents = ['a', 'b', 'c'].map((id, i) =>
    makeEvent(id, '2024-05-0' + (i + 1) + 'T12:00:00+08:00', '复习笔记 ' + id));
  await core.call({ op: 'write', revision: 0, documents });
  const growth = change => core.call({ op: 'memory', action: 'growth', change });
  const study = { kind: 'candidate', category: 'learning', text: '分段复习更有效', evidence: ['a'] };
  const reflect = () => core.call({ op: 'think', session: 'desktop' });
  decision = { action: 'grow', change: study };
  const { saved } = await reflect();
  assert.equal(saved.phase, 'candidate');
  const check = { kind: 'check', id: saved.id, supported: true, comparison: '通过回顾验证' };
  await assert.rejects(growth({ ...check, evidence: ['a'] }), /independent_evidence_required/);
  assert.equal((await growth({ ...check, evidence: ['b'] })).saved.phase, 'supported');
  await core.close();
  core = openCore(exe, dir, model);
  assert.equal((await growth()).items[0].phase, 'supported');
  decision = { action: 'grow', change: { kind: 'apply', id: saved.id } };
  await assert.rejects(reflect(), /host_only/);
  assert.equal(contexts.at(-1).growth.items[0].phase, 'supported');
  assert.equal((await growth({ ...check, supported: false, evidence: ['c'] })).saved.phase, 'disputed');
  await core.call({ op: 'memory', action: 'forget', id: 'a' });
  assert.equal((await growth()).items[0].phase, 'inactive');
  decision = { action: 'silent' };
  await reflect();
  assert.deepEqual(contexts.at(-1).growth.items, []);
  assert.equal((await core.call({ op: 'history', session: 'desktop' })).turns.length, 0);
});

test('A10 experience shapes judgment, correction/withdrawal clears traits and conclusions after restart with paraphrase', async t => {
  const base = resolve(import.meta.dirname, '../../scratch');
  mkdirSync(base, { recursive: true });
  const dir = mkdtempSync(join(base, 'a10-growth-'));
  let nextContent = '好的';
  const capturedRequests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks));
    capturedRequests.push(body.messages);
    res.setHeader('content-type', 'application/json');
    res.end(JSON.stringify({
      choices: [{ message: { role: 'assistant', content: nextContent }, finish_reason: 'stop' }],
    }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const model = { url: 'http://127.0.0.1:' + server.address().port + '/chat/completions', name: 'fixture' };
  let core = openCore(exe, dir, model);
  t.after(async () => {
    server.closeAllConnections();
    server.close();
    await core.close();
    rmSync(dir, { recursive: true, force: true, maxRetries: 2 });
  });

  // Seed user-authored persona, orientation, cross-day experiences, and multi-day interest evidence.
  const documents = [
    { key: 'workspace/CONSTITUTION.md', text: '用户设定的核心人格：温和克制。' },
    { key: 'prompts/ORIENTATION.md', text: '保持诚实，不编造外部执行结果。' },
    makeEvent('e1', '2026-11-01T10:00:00+08:00', '讨论方案时喜欢先看结构化对照表', {
      role: 'user', evidence: 'user_quote', quote: '讨论方案时先列对照表',
    }),
    makeEvent('e2', '2026-11-03T11:00:00+08:00', '再次用对照表比较两个设计选项', {
      role: 'user', evidence: 'observation',
    }),
    makeEvent('rel-explicit', '2026-11-04T09:00:00+08:00', '希望直接称呼名字', {
      role: 'user', evidence: 'user_quote', quote: '直接叫我名字就好',
    }),
    makeEvent('rel-guess', '2026-11-04T09:30:00+08:00', '看起来今天心情不错', {
      role: 'assistant', evidence: 'observation',
    }),
    // 5 distinct observations across >= 3 days and >= 7 days span for an established interest
    makeEvent('int1', '2026-10-01T08:00:00+08:00', '提到喜欢手冲浅烘咖啡'),
    makeEvent('int2', '2026-10-02T08:00:00+08:00', '分享浅烘豆研磨参数'),
    makeEvent('int3', '2026-10-05T08:00:00+08:00', '试了耶加雪菲手冲'),
    makeEvent('int4', '2026-10-08T08:00:00+08:00', '记录手冲水温变化'),
    makeEvent('int5', '2026-10-10T08:00:00+08:00', '周末继续研究手冲咖啡'),
  ];
  await core.call({ op: 'write', revision: 0, documents });

  const growth = change => core.call({ op: 'memory', action: 'growth', change });

  // 1. Multi-day interest upgrades to established; single guess stays candidate; user quote is explicit.
  const established = await growth({
    kind: 'candidate', category: 'interest', text: '手冲浅烘咖啡',
    evidence: ['int1', 'int2', 'int3', 'int4', 'int5'],
  });
  assert.equal(established.saved.phase, 'established');

  const singleGuess = await growth({
    kind: 'candidate', category: 'relationship', text: '可能喜欢热闹聚会',
    evidence: ['rel-guess'],
  });
  assert.equal(singleGuess.saved.phase, 'candidate');

  const explicitRel = await growth({
    kind: 'candidate', category: 'relationship', text: '直接叫我名字就好',
    evidence: ['rel-explicit'],
  });
  assert.equal(explicitRel.saved.phase, 'explicit');

  // 2. Learning conclusion & personality proposal driven by e1 + e2 (same-day proposal rejected).
  await assert.rejects(
    growth({ kind: 'propose', text: '单日提案', reason: '单日不足', evidence: ['e1'] }),
    /cross_day_evidence_required/,
  );

  nextContent = JSON.stringify({
    action: 'grow',
    change: {
      kind: 'propose',
      text: '讨论方案时主动用结构化对照表梳理利弊',
      reason: '11月1日与11月3日两次经历均体现对照表偏好',
      evidence: ['e1', 'e2'],
    },
  });
  const proposalRes = await core.call({ op: 'think', session: 'desktop' });
  assert.equal(proposalRes.action, 'grow');
  const proposalId = proposalRes.saved.id;
  assert.ok(proposalId);

  // Host applies the proposal -> version 1; user-authored persona & orientation remain untouched.
  const applied = await growth({ kind: 'apply', id: proposalId });
  assert.equal(applied.saved.version, 1);

  // Also record a supported learning conclusion backed by e1 + e2.
  const learnCand = await growth({
    kind: 'candidate', category: 'learning', text: '用结构化对照表汇报方案更清晰', evidence: ['e1'],
  });
  const learnSupported = await growth({
    kind: 'check', id: learnCand.saved.id, supported: true, comparison: '第二次使用依然奏效', evidence: ['e2'],
  });
  assert.equal(learnSupported.saved.phase, 'supported');

  // 3. Plan checkpoint with external=true stays awaiting_external; paused/done plan blocks checkpoints.
  const planned = await core.call({ op: 'memory', action: 'plan', kind: 'shared', text: '整理咖啡豆笔记' });
  const planId = planned.saved.id;
  const cp = await growth({ kind: 'checkpoint', id: planId, note: '等待外部导出', external: true });
  assert.equal(cp.saved.status, 'awaiting_external');
  await core.call({ op: 'memory', action: 'update', id: planId, status: 'paused', note: '先暂停' });
  await assert.rejects(
    growth({ kind: 'checkpoint', id: planId, note: '暂停后不能继续', external: false }),
    /inactive_intention/,
  );

  // 4. New experience shapes actual judgment & reply in chat.
  nextContent = '好的，我按你喜欢的对照表方式把两个方案并排理清了。';
  const firstChat = await core.call({ op: 'chat', session: 'desktop', text: '帮我比较一下方案A和方案B' });
  assert.equal(firstChat.reply, nextContent);
  const firstCtx = contextOf(capturedRequests.at(-1));
  assert.equal(firstCtx.persona, '用户设定的核心人格：温和克制。');
  assert.equal(firstCtx.orientation, '保持诚实，不编造外部执行结果。');
  assert.equal(firstCtx.traits, '讨论方案时主动用结构化对照表梳理利弊');
  assert.ok(firstCtx.growth.items.some(i => i.text === '用结构化对照表汇报方案更清晰' && i.phase === 'supported'));
  assert.ok(firstCtx.growth.items.some(i => i.text === '手冲浅烘咖啡' && i.phase === 'established'));
  assert.equal(firstCtx.growth.checkpoints.length, 0, 'paused plan checkpoint is hidden');

  // 5. Correct e1 (supersedes) and withdraw int1 (forget), then RESTART Core.
  await core.call({
    op: 'memory', action: 'remember', supersedes: 'e1',
    text: '现在更喜欢直接听结论，不需要对照表',
  });
  await core.call({ op: 'memory', action: 'forget', id: 'int1' });
  await core.close();
  core = openCore(exe, dir, model);

  // 6. Ask in a different way (paraphrased query) in both recall and chat.
  const recalled = await core.call({ op: 'memory', action: 'recall', query: '呈现方案的方式' });
  const recallJson = JSON.stringify(recalled);
  assert.ok(!recallJson.includes('结构化对照表'), 'superseded evidence must not appear in recall');
  assert.ok(!recallJson.includes('手冲浅烘咖啡'), 'withdrawn interest must not appear in recall');

  nextContent = '明白，我直接给你结论。';
  await core.call({ op: 'chat', session: 'desktop', text: '以后讨论选项时怎么汇报比较好？' });
  const afterMessages = capturedRequests.at(-1);
  const afterCtx = contextOf(afterMessages);
  assert.equal(afterCtx.traits, '', 'invalidated trait must be cleared from model request');
  assert.ok(
    !afterCtx.growth.items.some(i => i.text.includes('对照表') || i.text.includes('手冲浅烘咖啡')),
    'invalidated learning and interest must not appear in growth.items',
  );
  // Also verify the old reply turn that relied on the invalidated trait/learning is filtered from history!
  const nonContextMessages = afterMessages.filter(m => m.role !== 'system');
  assert.ok(
    !JSON.stringify(nonContextMessages).includes('按你喜欢的对照表方式'),
    'old reply turn citing invalidated trait/learning evidence must not leak into new model request',
  );

  // 7. Host can restore personality version back to version 0 with a reason.
  const restored = await growth({ kind: 'restore', version: 0, reason: '原证据已更正，回到基线' });
  assert.equal(restored.saved.version, 2);
  assert.equal(restored.saved.restoredFrom, 0);
  const hostSummary = await growth();
  assert.equal(hostSummary.version, 2);
  assert.ok(hostSummary.history.length >= 2);
});
