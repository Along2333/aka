import {test} from 'node:test';
import assert from 'node:assert/strict';
import {presentAlarm,chooseAct,lifeRows,touchResponse} from '../web/life.mjs';

test('an alarm waits for reading, rejects profile changes and acknowledges after display',async()=>{
  const events=[];
  let ready=false;
  const request=async(p,id)=>{events.push(id||'read');return {due:[{id:'ack',label:'tea'}]}};
  const show=label=>{events.push(label);return true};
  await presentAlarm('p',()=>ready,request,show);
  assert.deepEqual(events,[]);
  ready=true;
  await presentAlarm('p',()=>ready,async(...args)=>{ready=false;return request(...args)},show);
  assert.deepEqual(events,['read']);
  await presentAlarm('p',()=>true,request,show);
  assert.deepEqual(events,['read','read','tea','ack']);
});
test('task focus, touch saturation and mood inertia survive local feedback',()=>{
  const mood={valence:-.4,energy:.55,arousal:.5};
  assert.equal(touchResponse(mood,'head',1,true),null);
  assert.equal(touchResponse(mood,'paw',5,false),null);
  assert.ok(touchResponse(mood,'paw',1,false).valence<0);
  assert.notEqual(touchResponse(mood,'paw',1,false).cause,touchResponse(mood,'head',1,false).cause);
  assert.equal(chooseAct(['look','ponder'],'look','look',()=>0),'ponder');
});
test('timeline separates sampled posture from real work and suppresses unknown spans',()=>{
  const rows=lifeRows({log:[{kind:'delivered',at:4}],lifeToday:{recentSamplesNewestFirst:[{pose:'unknown',samples:3},{pose:'look',samples:3,firstUnix:1,lastUnix:3}]}},{look:'look',delivered:'seen'});
  assert.deepEqual(rows.map(x=>x.label),['seen','look']);
});

test('alarm acknowledgement retries after restart without replaying the label or crossing profiles',async()=>{
  const cache=new Map(),shown=[],acks=[];
  const storage={getItem:k=>cache.get(k),setItem:(k,v)=>cache.set(k,v)};
  let due={id:'a1',createdAt:'t1',label:'私密事项'},fail=true;
  const poll=(owner,visible=true)=>presentAlarm(owner,()=>true,async(p,id)=>{
    if(!id)return {due:[due]};
    acks.push(p);
    if(fail)throw Error('write failed');
  },async text=>{if(visible)shown.push(text);return visible},storage);
  await poll('one',false);
  assert.deepEqual(acks,[]);
  await assert.rejects(poll('one'),/write failed/);
  fail=false;
  await poll('one');await poll('two');
  due={...due,createdAt:'t2'};await poll('one');
  assert.deepEqual(acks,['one','one','two','one']);
  assert.equal(shown.length,3);
  assert.ok(!JSON.stringify([...cache.values()]).includes(due.label));
});
