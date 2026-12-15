import assert from 'node:assert/strict';
import { test } from 'node:test';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import {
  BUILTIN_STICKERS,
  parseStickerSegments,
  tokenizeTypingUnits,
} from '../web/stickers.mjs';

const webDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'web');

test('every built-in sticker has a matching PNG asset in web/stickers/qq-style', () => {
  assert.equal(BUILTIN_STICKERS.length, 24);
  for (const s of BUILTIN_STICKERS) {
    const filePath = join(webDir, 'stickers', 'qq-style', `${s.name}.png`);
    assert.ok(existsSync(filePath), `missing sticker asset: ${filePath}`);
  }
});

test('parseStickerSegments resolves known tokens and leaves unknown brackets as text', () => {
  const segs = parseStickerSegments('你好呀[微笑]，这事有点[未知标签]离谱[捂脸]');
  assert.equal(segs.length, 4);
  assert.deepEqual(segs[0], { kind: 'text', value: '你好呀' });
  assert.equal(segs[1].kind, 'sticker');
  assert.equal(segs[1].sticker.name, '微笑');
  assert.deepEqual(segs[2], { kind: 'text', value: '，这事有点[未知标签]离谱' });
  assert.equal(segs[3].kind, 'sticker');
  assert.equal(segs[3].sticker.name, '捂脸');
});

test('tokenizeTypingUnits keeps each sticker token as a single atomic unit', () => {
  const units = tokenizeTypingUnits('哈哈[狗头]！');
  assert.deepEqual(
    units.map(u => [u.token, u.isSticker]),
    [
      ['哈', false],
      ['哈', false],
      ['[狗头]', true],
      ['！', false],
    ],
  );
});
