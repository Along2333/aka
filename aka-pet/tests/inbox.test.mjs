import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createInbox, calmDesktop } from '../web/inbox.mjs';

const item = { id:'1', reply:'晚安', session:'desktop' };

test('a pending read cannot speak over the foreground or after switching profiles', async () => {
  let free = true;
  const delivered = [];
  let next;
  const inbox = createInbox({
    available: () => free,
    show: text => delivered.push(text),
    request: (profile, ack) => {
      if (ack) throw Error('early acknowledgement');
      next = Promise.withResolvers();
      return next.promise;
    },
  });
  inbox.select('a');
  const read = inbox.poll();
  free = false;
  next.resolve(item);
  await read;
  free = true;
  const changed = inbox.poll();
  inbox.select('b');
  next.resolve(item);
  await changed;
  assert.deepEqual(delivered, []);
});

test('a lost receipt retries after the bubble without replaying speech', async () => {
  const delivered = [];
  let acknowledged = false, fail = true;
  const inbox = createInbox({
    available: () => true,
    show: text => delivered.push(text),
    async request(profile, ack) {
      if (!ack) return acknowledged ? null : item;
      assert.deepEqual(delivered, [item.reply]);
      if (fail) throw Error('offline');
      acknowledged = ack === item.id;
    },
  });
  inbox.select('a');
  await assert.rejects(inbox.poll(), /offline/);
  fail = false;
  await inbox.poll();
  await inbox.poll();
  assert.equal(acknowledged, true);
  assert.deepEqual(delivered, [item.reply]);
});

test('input, fullscreen, absence and a busy transition prevent delivery',async()=>{
  for(const idleSeconds of [0,11,900,3600,undefined])assert(!calmDesktop({idleSeconds},false));
  assert(!calmDesktop({idleSeconds:30},true));
  assert(calmDesktop({idleSeconds:12},false));
  const sent=[],acks=[];
  let idle=11;
  const box=createInbox({available:()=>true,show:text=>sent.push(text),
    request:async(_,id)=>id?acks.push(id):item,recheck:async()=>calmDesktop({idleSeconds:idle},false)});
  box.select('sample');await box.poll();
  assert.deepEqual([sent,acks],[[],[]]);
  idle=30;await box.poll();assert.deepEqual([sent,acks],[[item.reply],[item.id]]);
});
test('restarting after rendering retries only the receipt and never stores content',async()=>{
  const cache=new Map(),sent=[];
  const storage={getItem:k=>cache.get(k),setItem:(k,v)=>cache.set(k,v)};
  let fail=true,receipts=0;
  const open=profile=>{
    const box=createInbox({storage,available:()=>true,show:t=>sent.push(t),
      request:async(_,id)=>{if(!id)return item;if(fail)throw Error('lost');receipts++}});
    box.select(profile);return box;
  };
  await assert.rejects(open('a').poll(),/lost/);
  assert(!JSON.stringify([...cache.values()]).includes(item.reply));
  fail=false;await open('a').poll();
  assert.equal(receipts,1);assert.deepEqual(sent,[item.reply]);
  await open('b').poll();assert.deepEqual(sent,[item.reply,item.reply]);
});
