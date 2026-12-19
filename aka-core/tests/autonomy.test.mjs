import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { openCore } from '../hosts/electron.cjs';

const exe = process.env.AKA_TEST_CORE_EXE || resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'),
  'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');

test('A11 automatic speech awaits acknowledgement across restart and foreground chat preempts generation',
  { timeout: 90000 }, async t => {
    const base = join(import.meta.dirname, '../../scratch');
    mkdirSync(base, { recursive: true });
    const root = mkdtempSync(join(base, 'autonomy-'));
    const clients = [], requests = [], notifications = [];
    const privateWork = Promise.withResolvers();
    const pending = Promise.withResolvers(), spoken = Promise.withResolvers();
    const server = createServer(async (req, res) => {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const { model, messages } = JSON.parse(Buffer.concat(chunks));
      if(messages[0].content.startsWith('Review a proposed spontaneous message')){
        const draft=JSON.parse(messages[1].content);
        assert.equal(draft.proposal,'早上好');
        res.setHeader('Content-Type','application/json');
        res.end(JSON.stringify({choices:[{message:{role:'assistant',content:JSON.stringify({verdict:'social'})},finish_reason:'stop'}]}));
        return;
      }
      requests.push(model);
      if (model === 'interrupted' && messages.at(-1).content !== 'foreground') {
        pending.resolve();
        return;
      }
      const content = model === 'private' ? JSON.stringify({action:'pursue',title:'灯光',progress:'记录逆光想法',next:'侧光'}) :
        model === 'speaker' ? JSON.stringify({ action: 'say', text: '早上好' }) : '你好';
      res.setHeader('Content-Type','application/json');
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content }, finish_reason: 'stop' }] }));
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(async () => {
      server.closeAllConnections();
      server.close();
      await Promise.all(clients.map(c => c.close()));
      rmSync(root, { recursive:true, force:true, maxRetries:2 });
    });
    function open(name) {
      const c = openCore(exe, join(root, name), {
        url: 'http://127.0.0.1:' + server.address().port + '/chat/completions', name,
      }, event => {
        if (name === 'private') { privateWork.resolve(event.result); return; }
        notifications.push(name);
        if (name === 'speaker') spoken.resolve(event.result);
      });
      clients.push(c);
      return c;
    }
    const configure = { op:'autonomy', session:'desktop', seconds:60,
      quietFrom:'00:00', quietUntil:'00:00', dailyBudget:1 };
    async function start(name, extra={}) {
      const c = open(name);
      await c.call({ op:'memory', action:'persona', text:'fixture' });
      await c.call({ ...configure, ...extra });
      return c;
    }
    const privateClient = await start('private',{sharing:false});
    const [a,b] = await Promise.all([start('speaker'), start('interrupted'),
      start('asleep',{sleeping:true}), start('quiet',{quiet:true}), start('budget',{dailyBudget:0})]);
    await pending.promise;
    const foreground = await b.call({ op:'chat', session:'desktop', text:'foreground' });
    assert.equal(foreground.reply,'你好');
    const result = await spoken.promise;
    assert.equal(result.reply,'早上好');
    assert.ok(result.deliveryId);
    assert.equal((await privateWork.promise).action,'pursue');
    assert.equal((await privateClient.call({op:'frontier',action:'get'})).projects[0].nextStep,'侧光');
    assert.equal(await privateClient.call({op:'inbox'}),null);
    assert.deepEqual((await privateClient.call({op:'history',session:'desktop'})).turns,[]);
    assert.deepEqual((await a.call({op:'history',session:'desktop'})).turns,[]);
    await a.close();
    const restarted = open('speaker');
    const runtime = await restarted.call({op:'runtime'});
    assert.equal(runtime.autonomySeconds,60);
    assert.equal(runtime.policy.used,1);
    const inbox = () => restarted.call({op:'inbox'});
    const next = await inbox();
    assert.equal(next.id,result.deliveryId);
    assert.equal(next.reply,result.reply);
    await assert.rejects(restarted.call({op:'inbox',ack:'other'}), /unknown_delivery/);
    for(let i=0;i<2;i++) assert.equal((await restarted.call({op:'inbox',ack:next.id})).accepted,next.id);
    assert.equal(await inbox(),null);
    assert.equal((await restarted.call({op:'history',session:'desktop'})).turns.length,1);
    await restarted.call({...configure,seconds:0});
    await restarted.close();
    const off = open('speaker');
    assert.equal((await off.call({op:'runtime'})).autonomySeconds,0);
    assert.equal(await off.call({op:'inbox'}),null);
    assert.deepEqual(notifications,['speaker']);
    assert.deepEqual(requests.sort(),['interrupted','interrupted','private','speaker']);
  });
