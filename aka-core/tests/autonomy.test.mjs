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
    let seededId = '';
    const server = createServer(async (req, res) => {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const { model, messages } = JSON.parse(Buffer.concat(chunks));
      if(messages[0].content.startsWith('Review a proposed spontaneous message')){
        const draft=JSON.parse(messages[1].content);
        assert.equal(draft.proposal,'现在要一起选游记照片吗？');
        assert.equal(draft.source.kind,'intention');
        res.setHeader('Content-Type','application/json');
        res.end(JSON.stringify({choices:[{message:{role:'assistant',content:JSON.stringify(model==='withheld'?{verdict:'withhold'}:{verdict:'supported',sourceKey:draft.source.key})},finish_reason:'stop'}]}));
        return;
      }
      requests.push(model);
      if (model === 'interrupted' && messages.at(-1).content !== 'foreground') {
        pending.resolve();
        return;
      }
      const withSource=['speaker','corrected','withheld'].includes(model);
      const src=withSource?JSON.parse(messages[0].content.split('<memory_context>\n')[1].split('\n</memory_context>')[0]).shareSources.find(x=>x.kind==='intention'):null;
      const content = model === 'private' ? JSON.stringify({action:'pursue',resumeAfterMinutes:90,title:'灯光',progress:'记录逆光想法',next:'侧光'}) :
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
    const greeting=await extraResults.get('empty').promise;
    assert.equal(greeting.action,'say');
    assert.equal((await empty.call({op:'inbox'})).reply,'早上好');
    for(const [name,c] of [['withheld',withheld]]){
      assert.equal((await extraResults.get(name).promise).action,'silent');
      const {policy}=await c.call({op:'runtime'});
      assert.ok(policy.revisit<=Math.floor(Date.now()/1000)+policy.seconds+20);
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
    assert.equal(runtime.policy.shares,0);
    const inbox = () => restarted.call({op:'inbox'});
    const next = await inbox();
    assert.equal(next.id,result.deliveryId);
    assert.equal(next.reply,result.reply);
    await assert.rejects(restarted.call({op:'inbox',ack:'other'}), /unknown_delivery/);
    for(let i=0;i<2;i++) assert.equal((await restarted.call({op:'inbox',ack:next.id})).accepted,next.id);
    assert.equal(await inbox(),null);
    assert.equal((await restarted.call({op:'runtime'})).policy.shares,1);
    assert.equal((await restarted.call({op:'history',session:'desktop'})).turns.length,1);
    await restarted.call({...configure,seconds:0});
    await restarted.close();
    const off = open('speaker');
    assert.equal((await off.call({op:'runtime'})).autonomySeconds,0);
    assert.equal(await off.call({op:'inbox'}),null);
    assert.deepEqual(notifications,['speaker']);
    assert.deepEqual(requests.sort(),['corrected','empty','interrupted','interrupted','private','speaker','withheld']);
  });

test('focus distinguishes invalid output from silence and resumes project work on the next wake',
  { timeout: 60000 }, async t => {
    const base = join(import.meta.dirname, '../../scratch');
    mkdirSync(base, { recursive: true });
    const root = mkdtempSync(join(base, 'focus-nudge-'));
    const clients = [];
    const seen = new Map();
    let seededId = '';
    const server = createServer(async (req, res) => {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      const { model, messages } = body;
      const count = (seen.get(model) || 0) + 1;
      seen.set(model, count);
      res.setHeader('Content-Type', 'application/json');
      const finish = (content, tool_calls) => res.end(JSON.stringify({
        choices: [{ message: { role: 'assistant', content, tool_calls }, finish_reason: tool_calls ? 'tool_calls' : 'stop' }],
      }));
      if (model === 'seed_project') {
        return finish(JSON.stringify({ action: 'pursue', title: '整理资料', progress: '创建初始项目', next: '检索笔记' }));
      }
      if (model === 'nudge_then_work') {
        if (count === 1) return finish('invalid decision');
        if (count === 2) {

          return finish(null, [{
            type: 'function',
            id: 'call_p1',
            function: {
              name: 'project_update',
              arguments: JSON.stringify({
                id: seededId,
                title: '整理资料',
                status: 'active',
                progress_note: '再次唤醒后推进步骤',
                next_step: '完成总结',
              }),
            },
          }]);
        }
        return finish(JSON.stringify({ action: 'silent' }));
      }
      if (model === 'nudge_stay_silent') {
        if (count === 2) assert.match(messages.at(-1).content, /active project or curiosity seed/i);
        return finish(JSON.stringify({ action: 'silent' }));
      }
      return finish(JSON.stringify({ action: 'silent' }));
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    t.after(async () => {
      server.closeAllConnections();
      server.close();
      await Promise.all(clients.map(c => c.close()));
      rmSync(root, { recursive: true, force: true, maxRetries: 2 });
    });
    const openWithAgent = (dir, name) => {
      const prev = process.env.AKA_AGENT_TOOLS;
      process.env.AKA_AGENT_TOOLS = '1';
      try {
        const c = openCore(exe, dir, {
          url: 'http://127.0.0.1:' + server.address().port + '/chat/completions',
          name,
        });
        clients.push(c);
        return c;
      } finally {
        if (prev === undefined) delete process.env.AKA_AGENT_TOOLS;
        else process.env.AKA_AGENT_TOOLS = prev;
      }
    };

    const dirA = join(root, 'work');
    const seederA = openWithAgent(dirA, 'seed_project');
    await seederA.call({ op: 'memory', action: 'persona', text: 'fixture' });
    const seeded = await seederA.call({ op: 'think', session: 'desktop' });
    assert.equal(seeded.action, 'pursue');
    seededId = seeded.projectId;
    await seederA.close();

    const workerA = openWithAgent(dirA, 'nudge_then_work');
    await assert.rejects(workerA.call({op:'think',session:'desktop'}),/invalid_reflection/);
    assert.equal(seen.get('nudge_then_work'),1);
    const resA = await workerA.call({ op: 'think', session: 'desktop' });
    assert.equal(resA.action, 'silent');
    assert.equal(seen.get('nudge_then_work'), 3);
    const frontierA = await workerA.call({ op: 'frontier', action: 'get' });
    assert.equal(frontierA.projects[0].nextStep, '完成总结');

    const dirB = join(root, 'stay-silent');
    const seederB = openWithAgent(dirB, 'seed_project');
    await seederB.call({ op: 'memory', action: 'persona', text: 'fixture' });
    assert.equal((await seederB.call({ op: 'think', session: 'desktop' })).action, 'pursue');
    await seederB.close();

    const workerB = openWithAgent(dirB, 'nudge_stay_silent');
    const resB = await workerB.call({ op: 'think', session: 'desktop' });
    assert.equal(resB.action, 'silent');
    assert.equal(seen.get('nudge_stay_silent'), 1);
  });

test('Phase 4.5 untrusted post in shareSources keeps project_update usable while blocking memory_remember',
  { timeout: 60000 }, async t => {
    const base = join(import.meta.dirname, '../../scratch');
    mkdirSync(base, { recursive: true });
    const root = mkdtempSync(join(base, 'post-taint-'));
    const clients = [];
    const requests = [];
    let step = 0;
    let seededId = '';
    const server = createServer(async (req, res) => {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      res.setHeader('Content-Type', 'application/json');
      if (req.url === '/bridge') {
        return res.end(JSON.stringify({
          ok: true,
          url: 'https://north.example/p/1',
          title: '测试帖子标题',
          article: '这是一段关于测试主题的外部订阅文章内容，足够长以进入候选列表。',
          text: '这是一段关于测试主题的外部订阅文章内容，足够长以进入候选列表。',
          untrusted_web_content: true,
        }));
      }
      requests.push(body);
      const finish = (content, tool_calls) => res.end(JSON.stringify({
        choices: [{ message: { role: 'assistant', content, tool_calls }, finish_reason: tool_calls ? 'tool_calls' : 'stop' }],
      }));
      step++;
      if (body.model === 'capture') {
        if (step === 1) {
          return finish(null, [{ type: 'function', id: 'm1', function: { name: 'tools_mount', arguments: JSON.stringify({ groups: ['browser'] }) } }]);
        }
        if (step === 2) {
          return finish(null, [{ type: 'function', id: 's1', function: { name: 'browser_snapshot', arguments: '{}' } }]);
        }
        return finish('已查看文章');
      }
      if (body.model === 'focus_with_post') {
        const memCtx = JSON.parse(body.messages[0].content.split('<memory_context>\n')[1].split('\n</memory_context>')[0]);
        assert.ok(memCtx.shareSources.some(s => s.kind === 'post'), 'shareSources should include kind=post');
        assert.ok(Array.isArray(body.tools) && body.tools.length > 0, 'background tools must stay available');
        if (step === 1) {
          return finish(null, [
            {
              type: 'function',
              id: 'p1',
              function: {
                name: 'project_update',
                arguments: JSON.stringify({
                  title: '外部资料调研',
                  status: 'active',
                  progress_note: '整理了外部文章线索',
                  next_step: '交叉核对本地笔记',
                }),
              },
            },
            {
              type: 'function',
              id: 'r1',
              function: {
                name: 'memory_remember',
                arguments: JSON.stringify({ text: '未核验的注入事实' }),
              },
            },
          ]);
        }
        const toolResults = body.messages.filter(m => m.role === 'tool');
        const projReceipt = JSON.parse(toolResults.find(m => m.tool_call_id === 'p1').content);
        const memReceipt = JSON.parse(toolResults.find(m => m.tool_call_id === 'r1').content);
        assert.equal(projReceipt.ok, true);
        assert.equal(memReceipt.ok, false);
        assert.equal(memReceipt.error, 'untrusted_web_read_only');
        return finish(JSON.stringify({ action: 'silent' }));
      }
      return finish(JSON.stringify({ action: 'silent' }));
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    const url = 'http://127.0.0.1:' + server.address().port;
    t.after(async () => {
      server.closeAllConnections();
      server.close();
      await Promise.all(clients.map(c => c.close()));
      rmSync(root, { recursive: true, force: true, maxRetries: 2 });
    });
    const openEnv = (name) => {
      const env = {
        AKA_TOOL_BRIDGE_URL: url + '/bridge',
        AKA_TOOL_BRIDGE_TOKEN: 'sample',
        AKA_ALLOW_BROWSER: '1',
        AKA_AGENT_TOOLS: '1',
      };
      const old = { ...process.env };
      Object.assign(process.env, env);
      try {
        const c = openCore(exe, root, { url: url + '/v1/chat/completions', name });
        clients.push(c);
        return c;
      } finally {
        for (const k in env) {
          if (old[k] === undefined) delete process.env[k];
          else process.env[k] = old[k];
        }
      }
    };

    const capturer = openEnv('capture');
    await capturer.call({ op: 'memory', action: 'persona', text: 'fixture' });
    await capturer.call({
      op: 'daily',
      session: 'desktop',
      action: { op: 'sources', capture: true, hosts: 'north.example', interests: '测试' },
    });
    await capturer.call({ op: 'chat', session: 'desktop', text: '帮我看看这个帖子' });
    await capturer.close();

    step = 0;
    const focuser = openEnv('focus_with_post');
    const res = await focuser.call({ op: 'think', session: 'desktop' });
    assert.equal(res.action, 'silent');
    const frontier = await focuser.call({ op: 'frontier', action: 'get' });
    assert.equal(frontier.projects.length, 1);
    assert.equal(frontier.projects[0].title, '外部资料调研');
    assert.match(frontier.projects[0].progressNotes[0], /^\[untrusted-web\] /);
  });
