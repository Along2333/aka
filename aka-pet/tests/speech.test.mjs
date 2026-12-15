import assert from 'node:assert/strict';
import { test } from 'node:test';
import { speechBeats, beatHoldMs } from '../web/speech.mjs';

test('short single reply stays one beat with expression and move cues', () => {
  const beats = speechBeats('[joy] [move:right] 你好呀！');
  assert.deepEqual(beats, [
    { mood: 'joy', move: { gait: 'walk', target: 'right' }, text: '你好呀！' },
  ]);
});

test('multi-paragraph reply splits into beats and inherits or switches mood', () => {
  const raw = [
    '[curious] 「打开自己的内部浏览器」是可以的。',
    '',
    '[calm] 不过开出来的是我这个窗口，不是你的 Edge。',
    '也不会动你的鼠标键盘。',
  ].join('\n');
  const beats = speechBeats(raw);
  assert.deepEqual(beats, [
    { mood: 'curious', text: '「打开自己的内部浏览器」是可以的。' },
    { mood: 'calm', text: '不过开出来的是我这个窗口，不是你的 Edge。' },
    { mood: 'calm', text: '也不会动你的鼠标键盘。' },
  ]);
});

test('long single paragraph auto-splits at sentence and clause boundaries', () => {
  const raw = '[calm] 「打开自己的内部浏览器」，是可以的，只是开出来的是我这个窗口，不是你的 Edge，也不会动你的鼠标键盘。如果你需要我帮你查资料或者打开某个网页，直接告诉我网址或关键词就行啦！';
  const beats = speechBeats(raw, { maxChars: 48 });
  assert.ok(beats.length >= 2, `expected >= 2 beats, got ${beats.length}`);
  for (const b of beats) {
    assert.equal(b.mood, 'calm');
    assert.ok(b.text.length <= 60, `beat too long (${b.text.length}): ${b.text}`);
  }
  assert.equal(beats.map(b => b.text).join(''), raw.replace('[calm] ', ''));
});

test('URLs and version numbers are not broken across beats', () => {
  const raw = '你可以看看 https://example.com/docs/v2.4.8/index.html 这个页面。这是原版 2.4.8 的说明文档，里面有详细步骤。';
  const beats = speechBeats(raw, { maxChars: 48 });
  assert.ok(beats.some(b => b.text.includes('https://example.com/docs/v2.4.8/index.html')));
  assert.ok(beats.some(b => b.text.includes('2.4.8')));
});

test('intermediate beat holds shorter than final beat', () => {
  const text = '这一段话大概有二十个字左右吧。';
  assert.ok(beatHoldMs(text, false) < beatHoldMs(text, true));
});
