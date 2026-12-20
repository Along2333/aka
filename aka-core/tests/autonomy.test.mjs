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
    const extraResults=new Map(['empty','withheld','corrected'].map(k=>[k,Promise.withResolvers()]));
    const privateWork = Promise.withResolvers();
    const pending = Promise.withResolvers(), spoken = Promise.withResolvers();
    const server = createServer(async (req, res) => {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const { model, messages } = JSON.parse(Buffer.concat(chunks));
      if(messages[0].content.startsWith('Review a proposed spontaneous message')){
        const draft=JSON.parse(messages[1].content);
        assert.equal(draft.proposal,'现在要一起选游记照片吗？');
        assert.equal(draft.source.kind,'intention');
        res.setHeader('Content-Type','application/json');
        res.end(JSON.stringify({choices:[{message:{role:'assistant',content:JSON.stringify({verdict:'supported',sourceKey:draft.source.key,worthwhile:model!=='withheld'})},finish_reason:'stop'}]}));
        return;
      }
      requests.push(model);
      if (model === 'interrupted' && messages.at(-1).content !== 'foreground') {
        pending.resolve();
        return;
      }
      const withSource=['speaker','corrected','withheld'].includes(model);
      const src=withSource?JSON.parse(messages[0].content.split('<memory_context>\n')[1].split('\n</memory_context>')[0]).shareSources.find(x=>x.kind==='intention'):null;
      const content = model === 'private' ? JSON.stringify({action:'pursue',title:'灯光',progress:'记录逆光想法',next:'侧光'}) :
        model === 'empty'?JSON.stringify({action:'say',text:'早上好'}):
        withSource ? JSON.stringify({ action: 'share',evidence:src.key,quote:'游记照片',text:'现在要一起选游记照片吗？' }) : '你好';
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
        if(extraResults.has(name)){extraResults.get(name).resolve(event.result);return;}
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
      await c.call({op:'write',revision:0,documents:[{key:'workspace/notes/sample.md',text:'local-only-passage'}]});
      await c.call({ op:'memory', action:'persona', text:'fixture' });
      if(['speaker','corrected','withheld'].includes(name))await c.call({op:'memory',action:'plan',kind:'shared',text:'一起挑选游记照片'});
      await c.call({ ...configure, ...extra });
      return c;
    }
    const privateClient = await start('private',{sharing:false});
    const [a,b,sleeping,quiet,limited] = await Promise.all([start('speaker'), start('interrupted'),
      start('asleep',{sleeping:true}), start('quiet',{quiet:true}), start('budget',{dailyBudget:0})]);
    const [empty,withheld,corrected]=await Promise.all([...extraResults.keys()].map(name=>start(name)));
    await pending.promise;
    const foreground = await b.call({ op:'chat', session:'desktop', text:'foreground' });
    assert.equal(foreground.reply,'你好');
    const result = await spoken.promise;
    assert.equal(result.reply,'现在要一起选游记照片吗？');
    assert.ok(result.deliveryId);
    assert.equal((await privateWork.promise).action,'pursue');
    assert.equal((await privateClient.call({op:'frontier',action:'get'})).projects[0].nextStep,'侧光');
    assert.equal(await privateClient.call({op:'inbox'}),null);
    assert.deepEqual((await privateClient.call({op:'history',session:'desktop'})).turns,[]);
    assert.deepEqual((await a.call({op:'history',session:'desktop'})).turns,[]);
    const agenda=async c=>(await c.call({op:'daily',session:'desktop',action:{op:'get',companion:true}})).agenda;
    const progress=await agenda(a);
    assert.equal(progress.next.step,'study');
    assert.equal(progress.lastStep.kind,'localRead');
    for(const c of [sleeping,quiet,limited]){
      const held=await agenda(c);
      assert.equal(held.next.read,0);
      assert.equal(held.lastStep,null);
    }
    for(const [name,c] of [['empty',empty],['withheld',withheld]]){
      assert.equal((await extraResults.get(name).promise).action,'silent');
      assert.equal(await c.call({op:'inbox'}),null);
      assert.equal((await c.call({op:'history',session:'desktop'})).turns.length,0);
    }
    const queued=await extraResults.get('corrected').promise;
    assert.ok(queued.deliveryId);
    const change=action=>corrected.call({op:'daily',session:'desktop',action:{companion:true,...action}});
    const {config}=await change({op:'get'});
    await change({op:'save',config:{...config,avoidTopics:['游记']}});
    assert.equal(await corrected.call({op:'inbox'}),null);
    await change({op:'save',config});
    assert.equal(await corrected.call({op:'inbox'}),null);
    assert.equal((await corrected.call({op:'history',session:'desktop'})).turns.length,0);
    await a.close();
    const restarted = open('speaker');
    assert.deepEqual((await agenda(restarted)).next,progress.next);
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
    assert.deepEqual(requests.sort(),['corrected','empty','interrupted','interrupted','private','speaker','withheld']);
  });
