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

import {replyParts, chatLines, lineIntervalMs, speechSequence} from '../web/speech.mjs';

test('quoted control tokens are literal in the transcript and cannot move the pet',()=>{
  for(const text of ['[wave]','[微笑]收到','[act:sleep]','【点头】','[move:right]','[run:left]']){
    const reply=replyParts(text,'复述 '+text);
    assert.deepEqual(reply,{text,literal:true});
    const beats=speechBeats(reply.text,reply);
    assert.equal(beats[0].text,text);
    assert.ok(beats.every(b=>b.literal&&!b.act&&!b.move));
  }
});
test('data preserves indentation and never executes embedded gestures',()=>{
  const text='~~~'.replaceAll('~',String.fromCharCode(96));
  for(const raw of [text+'js\n  [wave]\n'+text,'{"a":"[move:right]"}']){
    assert.deepEqual(replyParts(raw),{text:raw,literal:true});
  }
  assert.deepEqual(replyParts('[joy]欢迎回来'),{text:'欢迎回来',literal:false});
});

test('a serialized answer stays inert even when it contains an action',()=>{
  const wire='[checked_reply format="line" text="[act:sleep]"]';
  assert.deepEqual(replyParts(wire),{text:'[act:sleep]',literal:true});
  assert.equal(replyParts(wire,wire).text,wire);
});

test('known gesture hints do not leak, change posture, or consume quoted examples',()=>{
  for(const name of ['ponder','soft-sigh']){
    const text='['+name+']';
    assert.equal(replyParts(text+' Hello').text,'Hello');
    assert.equal(speechBeats(text+' Hello')[0].act,undefined);
    assert.deepEqual(replyParts(text,text),{text,literal:true});
  }
});

test('literal, code, data, and long paragraphs never receive short-line timing', () => {
  for (const raw of ['[act:bow]\n[move:left]', '~~~js\n  [wave]\n~~~', 'const a = 1;\nprint(a);', '{\n  "n": 1\n}']) {
    const parts = replyParts(raw, raw.startsWith('[') ? '复述 ' + raw : '');
    assert.ok(parts.literal);
    assert.deepEqual(chatLines(parts.text, parts.literal), [raw]);
    assert.deepEqual(speechSequence(parts.text, parts), [{ text: raw, literal: true, mood: 'calm' }]);
  }
  for (const raw of ['一句。还有一句。', '第一段\n\n第二段', '一\n二\n三\n四', '1. A\n2. B', '很长'.repeat(60)]) {
    assert.deepEqual(chatLines(raw), [raw]);
    assert.ok(speechSequence(raw).every(b => !b.intervalMs));
  }
  assert.equal(lineIntervalMs('嗯', 50), 450);
  assert.equal(lineIntervalMs('很长的一句', 300), 900);
});
