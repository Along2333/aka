import test from 'node:test';
import assert from 'node:assert/strict';
import { speechBeats } from '../web/speech.mjs';
import { restingMood } from '../web/continuity.mjs';

test('only a new expression renews the mood, including repeated cues', () => {
  const opts = { trackCues:true, initialMood:'sad' };
  const beats = speechBeats('嗯。\n[sad] 有一点。\n刚才也是。[sad]\n后来呢？', opts);
  assert.deepEqual(beats.map(b => !!b.explicitMood), [false,true,true,false]);
  assert.ok(beats.every(b => b.mood === 'sad'));
  assert.equal(speechBeats('[joy]', {...opts, literal:true})[0].explicitMood, undefined);
  assert.equal(restingMood({valence:.6}, 'sad', 44999), 'sad');
  assert.equal(restingMood({valence:.6}, 'sad', 45000), 'joy');
});

test('Chinese expression cues share the timer, while inline stickers stay visible', () => {
  const beats = speechBeats('[好奇]嗯？\n[偷笑]原来如此。[开心]', {trackCues:true});
  assert.deepEqual(beats.map(b => b.mood), ['curious', 'joy']);
  assert.ok(beats.every(b => b.explicitMood));
  assert.equal(beats[1].text, '[偷笑]原来如此。');
});
