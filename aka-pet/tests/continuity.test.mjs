import {test} from 'node:test';
import assert from 'node:assert/strict';
import {allowsAction, dialogueLayer, restingMood, idleActPool} from '../web/continuity.mjs';
import {Motion} from '../web/motion.mjs';
import {speechBeats, speechText} from '../web/speech.mjs';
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

test('Chinese cues, stickers and emphasis agree in history and speech',()=>{
  const raw = '[平静][act:sleep] **晚安** [微笑]';
  assert.deepEqual(speechBeats(raw,{initialMood:'joy'}),[
    {mood:'calm',act:'sleep',text:'晚安 [微笑]'},
  ]);
  assert.equal(speechText(raw),'晚安 [微笑]');
  assert.equal(speechText('请用 [act:bow] 做示例。[开心]'),'请用 [act:bow] 做示例。');
  assert.equal(speechBeats('你好[好奇]')[0].mood,'curious');
  assert.deepEqual(speechBeats('【平静】【睡觉】晚安'),[{mood:'calm',act:'睡觉',text:'晚安'}]);
});

test('sleep starts on its own beat and suppresses movement until wake',()=>{
  const beats = speechBeats('[开心][act:bow] 今天辛苦了。\n[平静][act:睡觉][move:left]\n晚安。\n[act:wake]早安。');
  const motion = new Motion();
  const states = beats.map(beat=>{
    const layer = dialogueLayer(motion.awake,null,beat);
    if(layer.sleep || layer.release) motion.sleep(layer.sleep);
    assert.ok(!layer.move);
    return [motion.awake,layer.gesture,beat.text];
  });
  assert.deepEqual(states,[
    [true,'bow','今天辛苦了。'],[false,null,''],[false,null,'晚安。'],[true,null,'早安。'],
  ]);
});

test('a reservation survives dialogue, task release and other manual gestures',()=>{
  const state = {awake:false,reserved:true};
  for(const source of ['task','manual','dialogue','ambient']){
    for(const action of ['stand','站立','wave','move','touch','drop']){
      assert.equal(allowsAction(state,source,action),false);
    }
    assert.equal(allowsAction(state,source,'起床'),source==='manual');
  }
  assert.equal(dialogueLayer(false,null,{act:'wake'},state).release,false);
});

test('held activities reject immediate sleep and movement, including during transitions',()=>{
  const state = {awake:true,held:true};
  const layer = dialogueLayer(true,'ponder',{act:'sleep',move:{target:'left'}},state);
  assert.equal(layer.next,'ponder');
  assert.ok(!layer.sleep && !layer.move && !layer.gesture);
  assert.ok(allowsAction(state,'task','stand'));
  assert.ok(!allowsAction(state,'ambient','touch'));
  assert.ok(!allowsAction({awake:false},'manual','unknown'));
  assert.equal(dialogueLayer(true,null,{act:'看书'}).next,'browse-read');
});
