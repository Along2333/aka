import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readingClock,escapeSpot} from '../web/comfort.mjs';
import {speechText} from '../web/speech.mjs';
test('hover and pin pause the remaining time without resetting a paragraph',()=>{
  let now=0;const clock=readingClock(()=>now);
  clock.set(8000);clock.resume();now=3500;clock.pause();now+=5000;clock.pause();
  assert.equal(clock.resume(),4500);
  now+=1000;clock.pause();assert.equal(clock.resume(),3500);
  clock.set(0);assert.equal(clock.resume(),0);
});
test('the clipboard keeps paragraph breaks and stickers, excluding motion cues',()=>{
  assert.equal(speechText('[move:center][wave] Hello [微笑]\n[joy] World[act:bow]'),'Hello [微笑]\nWorld');
});
test('avoidance uses physical coordinates on secondary displays and respects unobstructed space',()=>{
  const s={winX:-1900,winY:600,winW:400,winH:440,railY:600,screen:[-1920,0,1920,1080],workX:-1920,workW:1920,foreground:[-1920,0,-960,1040]};
  assert.equal(escapeSpot(s).x,-400);
  assert.equal(escapeSpot({...s,winX:-400}),null);
  assert.equal(escapeSpot({...s,foreground:[-1920,0,0,1080]}),'fullscreen');
  const f={...s,foreground:[-1920,0,0,1040]};
  assert.equal(escapeSpot(f),null);
  assert.equal(escapeSpot({...f,caret:[-1680,860]}).x,-400);
  assert.equal(escapeSpot({...f,cursor:[-1680,900]}).x,-400);
  assert.equal(escapeSpot({...s,winX:-400},true).x,-1920);
});
