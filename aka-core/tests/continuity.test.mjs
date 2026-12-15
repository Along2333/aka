import assert from 'node:assert/strict';
import { test } from 'node:test';
import { replay } from './memory-replay.mjs';

test('A5 can recover a requested detail beyond the projected partner profile', async t => {
  const head = '平时喜欢做手工。';
  const tail = '偏爱琥珀色。';
  const text = head + '\n' + '练习手工。\n'.repeat(500) + '\n' + tail;
  const [row] = await replay([{ key: 'workspace/PARTNER.md', text }], ['我偏爱什么颜色？']);
  assert.ok(row.context.partner.startsWith(head));
  t.diagnostic('partner characters stored=' + [...text].length + ' delivered=' + [...row.context.partner].length);
  assert.ok(JSON.stringify(row.context.notes).includes(tail));
  assert.ok(row.context.projected.includes('workspace/PARTNER.md'));
});
