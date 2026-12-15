import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createInbox } from '../web/inbox.mjs';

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
