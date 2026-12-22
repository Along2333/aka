import assert from 'node:assert/strict';
import { test } from 'node:test';
import { submitOnReturn } from '../web/composer.mjs';
import { suspendedPose } from '../web/live2d.mjs';
import {
  getStickers, loadUserStickers, parseStickerSegments, setStickers, tokenizeTypingUnits,
} from '../web/stickers.mjs';

test('a custom sticker shadows a built-in until the next refresh', t => {
  t.after(() => setStickers());
  const original = getStickers().find(item => item.name === '微笑');
  loadUserStickers([{ name: original.name, url: 'local.png' }, null, { name: 'a+b', url: 'plus.png' }]);
  const [face, plus, text] = parseStickerSegments('[微笑][a+b][ab]');
  assert.equal(face.sticker.url, 'local.png');
  assert.equal(plus.sticker.name, 'a+b');
  assert.equal(text.value, '[ab]');
  loadUserStickers([]);
  assert.deepEqual(parseStickerSegments('[微笑]')[0].sticker, original);
});

test('typing preserves Unicode, nested unknown brackets and the short-token limit', t => {
  t.after(() => setStickers());
  const name = '长'.repeat(26);
  setStickers([{ name: 'a', url: 'short' }, { name, url: 'long' }]);
  const source = '🐟[[a]][' + name + ']';
  const units = tokenizeTypingUnits(source);
  assert.equal(units[0].token, '🐟');
  assert.deepEqual(units.filter(u => u.isSticker).map(u => u.token), ['[a]']);
  assert.equal(units.map(u => u.token).join(''), source);
  assert.equal(parseStickerSegments(source).at(-1).sticker.url, 'long');
});

test('only plain Enter submits while typing or composing', () => {
  let submitted = 0;
  const currentTarget = { form: { requestSubmit() { submitted++; } } };
  for (const options of [{ isComposing: true }, { shiftKey: true }, { key: 'Tab' }, {}]) {
    const e = Object.assign(new Event('keydown', { cancelable: true }), { key: 'Enter' }, options);
    Object.defineProperty(e, 'currentTarget', { value: currentTarget });
    submitOnReturn(e);
    assert.equal(e.defaultPrevented, Object.keys(options).length === 0);
  }
  assert.equal(submitted, 1);
});

test('drag balances the arms, limits tilt and freezes oscillation with reduced motion', () => {
  const right = suspendedPose(900, 0, 1, true);
  const left = suspendedPose(-900, 0, 2, true);
  assert.equal(right.ParamArmL, left.ParamArmR);
  assert.ok(right.ParamAngleZ < 0 && left.ParamAngleZ > 0);
  assert.deepEqual(right, suspendedPose(900, 0, 5, true));
  for (const vx of [-1e6, 0, 1e6]) {
    const pose = suspendedPose(vx, -vx, 3, false);
    assert.ok(Math.abs(pose.ParamBodyAngleZ) <= 10 && Math.abs(pose.ParamAngleZ) <= 28);
    assert.ok(Math.abs(pose.ParamLegWalk) <= 1);
  }
});
