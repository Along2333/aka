import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { test } from 'node:test';
import { Motion, reactions, presentation } from '../web/motion.mjs';
import { createRenderer, desktopRenderer } from '../web/renderer.mjs';
import { strings } from '../web/strings.mjs';
import { buildVocabulary } from '../web/live2d.mjs';

test('only playable figure words and their aliases resolve', () => {
  const names = buildVocabulary({FileReferences:{Motions:{wave:[]}}}, [
    {id:'wave', names:{zh:['招手','打招呼']}},
    {id:'missing', names:{zh:['未安装']}},
  ]);
  assert.equal(names.get('招手'),'wave');
  assert.equal(names.get('wave'),'wave');
  assert.ok(!names.has('未安装') && !names.has('missing'));
});

test('repeated gestures restart once per request and speech ends on sleep', () => {
  const motion = new Motion();
  motion.play('wave');
  const first = motion.step(.1).playId;
  assert.equal(motion.step(.1).playId,first);
  motion.play('wave',1);
  assert.notEqual(motion.step(.1).playId,first);
  assert.ok(motion.pose.speaking);
  motion.sleep(true);
  assert.ok(motion.step(.1).asleep && !motion.pose.speaking);
  motion.grab(true);
  assert.ok(motion.step(.1).held && !motion.pose.asleep);
});

function run(motion, seconds, fps=60) {
  const frames=[];
  for (let i=0;i<seconds*fps;i++) frames.push({...motion.step(1/fps)});
  return frames;
}

test('joint motion is stable across active, idle and low frame rates', () => {
  for (const fps of [12,24,60,144]) {
    const rig=new Motion();
    rig.play('hop');
    const frames=run(rig,2,fps);
    const peak=Math.max(...frames.map(p=>p.height));
    assert.ok(peak>29 && peak<34);
    assert.ok(frames.some(p=>p.squash>.02));
    assert.equal(rig.height,0);
    assert.equal(rig.active,false);
    assert.ok(frames.every(p=>p.height>=0 && Object.values(p).every(v=>typeof v!=='number'||Number.isFinite(v))));
  }
});

test('grabbing interrupts a gesture, holds the body and settles after release',()=>{
  const rig=new Motion();
  rig.play(reactions.paw);
  run(rig,.5);
  assert.ok(rig.pose.wave>.6);
  rig.grab(true);
  rig.play('hop');
  run(rig,.5);
  assert.ok(rig.height>20 && rig.pose.wave<.1);
  rig.grab(false);
  run(rig,1);
  assert.equal(rig.height,0);
  assert.ok(rig.pose.lift<.01);
});

test('reduced motion preserves responsive expressions without a ballistic jump',()=>{
  const rig=new Motion(true);
  rig.play('joy',1);
  run(rig,.4);
  assert.ok(rig.pose.smile>.9 && rig.pose.mouth>.2);
  assert.equal(rig.height,0);
  rig.sleep(true);
  run(rig,1);
  assert.ok(rig.pose.shut>.95 && rig.pose.mouth<.01);
  rig.sleep(false);
  run(rig,.3);
  assert.equal(rig.pose.action,'wave');
});

test('only supported expression cues change the pose',()=>{
  assert.deepEqual(presentation('[joy] 你好'),{mood:'joy',text:'你好'});
  assert.deepEqual(presentation('[unknown] ok'),{mood:'calm',text:'[unknown] ok'});
  assert.equal(presentation('a [joy] b').mood,'calm');
});

test('replacing a skin releases the previous renderer without resetting motion',()=>{
  const rig = new Motion();
  const container = new Set();
  const skin = name => target => {
    target.add(name);
    let pose;
    return { draw(p){pose=p;}, hit(){return pose.action;}, destroy(){target.delete(name);} };
  };
  const renderer=createRenderer(container,skin('one'));
  rig.play('twirl');
  renderer.draw(rig.step(.1));
  renderer.replace(skin('two'));
  renderer.draw(rig.step(.1));
  assert.deepEqual([...container],['two']);
  assert.equal(renderer.hit(),'twirl');
  renderer.destroy();
  assert.equal(container.size,0);
});

test('all controls have labels in every supported locale',()=>{
  for(const lang of ['zh','zh-TW','ja','ko','en','es-419','pt-BR','it','fr','ru','de'])
    for(const label of Object.values(strings(lang))) assert.ok(label?.trim());
});

test('the offline default draws Dafeiyu offline and falls back to the built-in rig', async () => {
  const attributes = new Map();
  const container = {
    set innerHTML(svg) {
      for (const [, file] of svg.matchAll(/<image href="([^"]+)"/g)) {
        assert.ok(existsSync(new URL('../web/' + file, import.meta.url)), file);
      }
      const parts = [...svg.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => ({
        id,
        getAttribute: name => attributes.get(id + name),
        setAttribute: (name, value) => attributes.set(id + name, value),
      }));
      this.firstElementChild = { querySelectorAll: () => parts, remove() {} };
    },
  };
  const actor = await desktopRenderer(container);
  assert.equal(actor.figureMode, 'dafeiyu');
  actor.draw(new Motion().step(0.1));
  assert.match(attributes.get('tailtransform'), /rotate/);
  const motion = new Motion();
  const restingArm = attributes.get('armLtransform');
  motion.play('wave');
  for (let i = 0; i < 30; i++) actor.draw(motion.step(1 / 60));
  assert.notEqual(attributes.get('armLtransform'), restingArm);
  actor.perform('sleep', value => motion.sleep(value));
  for (let i = 0; i < 60; i++) actor.draw(motion.step(1 / 60));
  assert.ok(Number(attributes.get('sleepopacity')) > .95);
  assert.ok(Number(attributes.get('eyeLopacity')) < .05);
  assert.equal(await actor.setFigure('fox'), 'dafeiyu');
  assert.equal(await actor.setFigure('unknown'), 'dafeiyu');
  actor.destroy();
});
