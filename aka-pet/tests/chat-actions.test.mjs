import assert from 'node:assert/strict';
import { test } from 'node:test';
import { speechBeats } from '../web/speech.mjs';

test('movement and wave play together before or after speech', () => {
  for (const text of ['[move:center][wave] Hi', 'Hi [move:center][wave]', '[wave][move:center] Hi']) {
    assert.deepEqual(speechBeats(text), [{ text: 'Hi', mood: 'wave', move: { gait: 'walk', target: 'center' } }]);
  }
});

test('a gesture without text still plays and carries mood into the next line', () => {
  assert.deepEqual(speechBeats('[move:center][wave]\nHi [微笑] [unknown]'), [
    { text: '', mood: 'wave', move: { gait: 'walk', target: 'center' } },
    { text: 'Hi [微笑] [unknown]', mood: 'wave' },
  ]);
});

test('a trailing action applies once and leaves inline examples alone', () => {
  const beats = speechBeats('[joy] Hi [wave] there.[act:bow]\n[move:left][calm] OK');
  assert.deepEqual(beats[0], { text: 'Hi [wave] there.', mood: 'joy', act: 'bow' });
  assert.equal(beats[1].mood, 'calm');
});
