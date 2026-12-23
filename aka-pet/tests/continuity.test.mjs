import {test} from 'node:test';
import assert from 'node:assert/strict';
import {dialogueLayer,restingMood,idleActPool} from '../web/continuity.mjs';
import {Motion} from '../web/motion.mjs';
import {speechBeats} from '../web/speech.mjs';
test('sleep, reading and quiet idle survive chat cues until explicitly released',()=>{
  for(const [awake,base] of [[false,null],[true,'browse-read'],[true,'look']]){
    const [beat]=speechBeats('[joy][act:bow][move:center] Hello');
    const layer=dialogueLayer(awake,base,beat);
    assert.equal(layer.next,base);assert(!layer.gesture);assert(!layer.move);assert(!layer.release);
    const [wake]=speechBeats('[act:wake] Hello');
    assert(dialogueLayer(awake,base,wake).release);
  }
  const motion=new Motion(false);
  motion.play('joy',1,true);
  assert.equal(motion.velocity,0);
});
test('recent expression fades to affect and an explicit cue takes precedence',()=>{
  const affect={valence:-.5,arousal:.3,energy:.8};
  const initialMood=restingMood(affect,'joy',1200);
  assert.equal(speechBeats('Hello',{initialMood})[0].mood,'joy');
  assert.equal(speechBeats('[blush] Hello',{initialMood})[0].mood,'blush');
  assert.equal(restingMood(affect,'joy',60000),'sad');
  assert.equal(restingMood({valence:-.4,arousal:.55,energy:.7},'joy',60000),'pout');
});
test('idleActPool distinguishes sleepy, pouty, wistful, excited and affectionate states',()=>{
  assert(idleActPool({valence:.5,arousal:.6,energy:.2}).includes('sleepy'));
  assert(idleActPool({valence:-.35,arousal:.55,energy:.7}).includes('pout-stern'));
  assert(idleActPool({valence:-.35,arousal:.25,energy:.7}).includes('worried-soft'));
  assert(idleActPool({valence:.6,arousal:.7,energy:.8}).includes('dance'));
  assert(idleActPool({valence:.35,arousal:.35,energy:.7}).includes('bright-expect'));
});
