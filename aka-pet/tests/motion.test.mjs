import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { Motion, reactions, presentation } from '../web/motion.mjs';
import { createRenderer } from '../web/renderer.mjs';
import { strings } from '../web/strings.mjs';
import { createPlayer, sequences, hitPaths } from '../web/dafeiyu.mjs';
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

const asset = file => new URL('../web/dafeiyu/' + file, import.meta.url);
const manifest = JSON.parse(readFileSync(asset('manifest.v4.json'), 'utf8'));
const masks = readFileSync(asset('hitmasks.bin'));
const ready = () => true;

test('the offline player can address every frame and its silhouette', () => {
  const clips = sequences(manifest);
  for (const [sheet, info] of Object.entries(manifest.atlases)) {
    const data = readFileSync(asset(sheet + '-512.webp'));
    assert.equal(data.toString('ascii', 8, 12), 'WEBP');
    for (let cell = 0; cell < info.frames.length; cell++) {
      const paths = hitPaths(masks, info.offset, sheet, cell);
      assert.ok(paths.head && paths.body, sheet + ' ' + cell);
    }
  }
  for (const [name, frames] of clips) {
    for (const { sheet, cell, ms } of frames) {
      assert.ok(cell >= 0 && cell < manifest.atlases[sheet].frames.length, name);
      assert.ok(ms > 0, name);
    }
  }
});

test('a greeting plays through the hand raise and return, then restores the selected activity', () => {
  for (const fps of [24, 60]) {
    const player = createPlayer(manifest);
    const m = new Motion();
    player.setActivity('ponder');
    player.step(m.pose, ready);
    assert.equal(player.observedPose, 'ponder');
    assert.ok(player.perform('wave'));
    const seen = new Set();
    for (const p of run(m, 1.5, fps)) {
      const frame = player.step(p, ready);
      if (frame.name === 'wave') seen.add(frame.cell);
    }
    assert.deepEqual([...seen], manifest.atlases['dense-wave'].frames.map((_, i) => i));
    assert.equal(player.observedPose, 'ponder');
    assert.equal(player.setActivity('missing-clip'), false);
  }
});

test('loading a new sheet keeps the last displayed pose until the new frame can be drawn', () => {
  const player = createPlayer(manifest);
  const m = new Motion();
  player.step(m.pose, ready);
  player.setActivity('browse-read');
  for (const p of run(m, 1, 60)) assert.equal(player.step(p, () => false), null);
  assert.equal(player.observedPose, 'stand');
  assert.equal(player.step(m.step(.016), ready).sheet, 'work-feedback');
  assert.equal(player.observedPose, 'browse-read');
});

test('locomotion turns into a mirrored walk cycle and faces forward after stopping', () => {
  for (const direction of [-1, 1]) {
    const player = createPlayer(manifest);
    const m = new Motion();
    player.setLocomotion('walk', direction);
    const walk = run(m, 1.6).map(p => player.step(p, ready));
    const steps = walk.filter(frame => frame.sheet === 'inbetween-walk');
    assert.equal(new Set(steps.map(f => f.cell)).size, manifest.atlases['inbetween-walk'].frames.length);
    assert.ok(steps.every(f => f.flip === (direction < 0)));
    player.setLocomotion(null, 0);
    const stop = run(m, .6).map(p => player.step(p, ready));
    const turn = frames => frames.filter(f => f.sheet.startsWith('motion-turn')).map(f => f.cell);
    assert.deepEqual([...new Set(turn(walk))], [...new Set(turn(stop))].reverse());
    assert.equal(stop.at(-1).name, 'idle');
    assert.equal(player.observedPose, 'stand');
  }
});

test('grabbing interrupts a gesture and sleep holds the curled pose until wake finishes', () => {
  const player = createPlayer(manifest);
  const m = new Motion();
  player.perform('dance');
  m.grab(true);
  assert.equal(player.step(m.step(.05), ready).name, 'drag');
  m.grab(false);
  assert.equal(player.step(m.step(.05), ready).name, 'land');
  player.perform('sleep', value => m.sleep(value));
  const frames = run(m, 4, 24).map(p => player.step(p, ready));
  assert.equal(player.observedPose, 'sleep');
  assert.equal(frames.at(-1).cell, manifest.atlases['inbetween-sleep'].frames.length - 1);
  assert.deepEqual(frames.at(-1), frames.at(-20));
  m.sleep(false);
  assert.equal(player.step(m.step(.01), ready).name, 'wake');
  player.setActivity(null);
  assert.equal(player.step(m.step(.01), ready).name, 'wake');
  for (const p of run(m, 2)) player.step(p, ready);
  assert.equal(player.observedPose, 'stand');
});

test('reduced motion holds a representative pose and still blinks at rest', () => {
  const player = createPlayer(manifest);
  const m = new Motion(true);
  player.perform('dance');
  const cells = run(m, 1).map(p => player.step(p, ready).cell);
  assert.equal(new Set(cells).size, 1);
  player.setActivity(null);
  const blink = [0, .5, 1, .5, 0].map(shut => player.step({ ...m.pose, shut }, ready).cell);
  assert.deepEqual(blink, [0, 2, 1, 2, 0]);
});
