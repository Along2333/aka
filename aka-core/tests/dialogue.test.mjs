import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { setImmediate } from 'node:timers/promises';
import { openCore } from '../hosts/electron.cjs';

const target = resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname, '..', 'target'));
const exe = process.env.AKA_TEST_CORE_EXE || join(target, 'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');
const chat = (text, session = 'a') => ({ op: 'chat', session, text });
const history = (client, session = 'a') => client.call({ op: 'history', session });
const stream = text => ({ ...chat(text), stream: true });
const delta = content => 'data: ' + JSON.stringify({ choices: [{ delta: { content } }] }) + '\r\n\r\n';

function answer(response, content) {
  response.setHeader('Content-Type', 'application/json');
  response.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content }, finish_reason: 'stop' }] }));
}

async function fixture(t, respond, review = ({source})=>source ?
  {verdict:'supported',sourceKey:source.key} : {verdict:'social'}) {
  const reviews=[];
  const scratch = join(import.meta.dirname, '../../scratch');
  mkdirSync(scratch, { recursive: true });
  const root = mkdtempSync(join(scratch, 'dialogue-'));
  const requests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks));
    if (body.messages[0].content.startsWith('Review a proposed spontaneous message')) {
      assert.equal(body.tools,undefined);
      const payload=JSON.parse(body.messages[1].content);
      reviews.push(payload);
      return answer(res,JSON.stringify(await review(payload)));
    }
    requests.push({ body, auth: req.headers.authorization, url: req.url, method: req.method });
    await respond(res, body, requests.length);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const model = { url: 'http://127.0.0.1:' + server.address().port + '/api/chat/completions',
    name: 'fixture', apiKey: crypto.randomUUID(), prompt: 'Sample companion.' };
  const clients = [];
  const open = (settings = model) => {
    const client = openCore(exe, root, settings);
    clients.push(client);
    return client;
  };
  t.after(async () => {
    server.closeAllConnections();
    server.close();
    await Promise.all(clients.map(c => c.close()));
    rmSync(root, { recursive: true, force: true, maxRetries: 2 });
  });
  return { root, open, model, requests, reviews };
}

test('a valid snapshot from another profile cannot be substituted even with the same persona', async t=>{
  const a=await fixture(t,()=>{}),b=await fixture(t,()=>{});
  const x=a.open(),y=b.open();
  for(const core of [x,y]) await memory(core,'persona',{text:'shared default'});
  await memory(y,'remember',{text:'only in B'});
  const first=await x.call({op:'snapshot'}),second=await y.call({op:'snapshot'});
  const {copyFileSync}=await import('node:fs');
  copyFileSync(join(b.root,'memory-snapshots',second.name),join(a.root,'memory-snapshots',first.name));
  await assert.rejects(x.call({op:'restore_snapshot',name:first.name}),/snapshot_untrusted/);
  assert.deepEqual((await memory(x,'recall',{query:'only in B'})).memories,[]);
});

test('changed content in a structurally sound snapshot fails verification', async t=>{
  const {open,root}=await fixture(t,()=>{});
  const core=open();
  await memory(core,'persona',{text:'original'});
  const {name}=await core.call({op:'snapshot'});
  const {DatabaseSync}=await import('node:sqlite');
  const db=new DatabaseSync(join(root,'memory-snapshots',name));
  db.exec("UPDATE documents SET body='altered' WHERE key='workspace/CONSTITUTION.md'");
  assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check,'ok');
  db.close();
  await assert.rejects(core.call({op:'restore_snapshot',name}),/snapshot_untrusted/);
});

test('a memory tool citation survives a failed second model call, restart and retry', async t=>{
  const {open}=await fixture(t,(res,_,n)=>{
    if(n===2){res.writeHead(503);res.end();return;}
    if(n>2)return answer(res,'重试成功');
    res.setHeader('Content-Type','application/json');
    res.end(JSON.stringify({choices:[{finish_reason:'tool_calls',message:{role:'assistant',content:null,
      tool_calls:[{id:'m',type:'function',function:{name:'memory_remember',arguments:JSON.stringify({text:'周末逛书店',quote:'去了旧书店'})}}]}}]}));
  });
  const old=process.env.AKA_AGENT_TOOLS;
  process.env.AKA_AGENT_TOOLS='1';
  let c;
  try{c=open();}finally{if(old==null)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old;}
  const input={...chat('今天去了旧书店'),sourceId};
  await assert.rejects(c.call(input),/model_unavailable/);
  await c.close();c=open();
  const m=(await memory(c,'recall',{query:'周末逛书店'})).memories[0];
  const original=()=>c.call({op:'transcript',session:'a',filter:{id:m.source.messageId}});
  assert.deepEqual((await original()).messages.map(m=>m.text),[input.text]);
  assert.equal((await history(c)).turns.length,0);
  await c.call(input);
  assert.equal((await original()).messages.length,1);
});

test('withdrawing a handoff preserves independent user quotes, topics and model history lookup',async t=>{
  const outputs=[
    {reply:'记住了',memory:{summary:'只喝花茶',quote:'只喝花茶'}},
    {reply:'后来呢',topics:{open:[{user:'码头在修路'}]}},
    {memory_request:{op:'history_search',source:'aka',query:'码头在修路'}},'嗯'
  ];
  const {open,requests}=await fixture(t,(res,_,n)=>answer(res,typeof outputs[n-1]==='string'?outputs[n-1]:JSON.stringify(outputs[n-1])));
  const c=open();
  const first=await c.call(chat('我只喝花茶'));
  await c.call(chat('码头在修路'));
  assert.ok(savedContext(requests[1]).handoffs.some(v=>v.id===first.memory.id));
  await memory(c,'forget',{id:first.memory.id});
  await c.call(chat('查一下之前的话'));
  const ctx=savedContext(requests.at(-1));
  assert.equal(ctx.openTopics[0].quotes.user,'码头在修路');
  assert.equal(ctx.lookups[0].aka.messages[0].text,'码头在修路');
  assert.ok(!JSON.stringify(requests.at(-1)).includes('只喝花茶'));
});

test('nine interruptions keep every original while a unique quote can cite a pending input',async t=>{
  let ready;
  const {open,requests}=await fixture(t,(res,_,n)=>{
    if(n<10){ready.resolve();return;}
    answer(res,JSON.stringify({reply:'知道了',memory:{summary:'喜欢话剧',quote:'我每周都去看话剧'}}));
  });
  const c=open();
  for(let i=1;i<=9;i++){
    ready=Promise.withResolvers();
    const text=i===8?'我每周都去看话剧':'暂存'+i;
    const paused=assert.rejects(c.call(chat(text)),/paused/);
    await ready.promise;
    await c.call({op:'pause',session:'a'});await paused;
  }
  await c.call(chat('一般是周日'));
  const full=(await c.call({op:'transcript',session:'a',filter:{role:'user'}})).messages;
  assert.equal(full.length,10);
  assert.equal(full.at(-1).text,'暂存1');
  const ctx=savedContext(requests.at(-1));
  assert.equal(ctx.interruptedTurns.length,8);
  const source=(await memory(c,'recall',{query:'喜欢话剧'})).memories[0].source;
  assert.equal(source.messageId,full.find(m=>m.text===source.quote).id);
  assert.equal(source.messageId,ctx.interruptedTurns.at(-2).messageId);
});

test('explicit re-entry creates a new visible memory without reactivating the forgotten chain',async t=>{
  const {open}=await fixture(t,()=>{});
  const c=open();
  const a=(await memory(c,'remember',{text:'只喝花茶'})).saved;
  const b=(await memory(c,'remember',{text:'改喝绿茶',supersedes:a.id})).saved;
  await memory(c,'forget',{id:b.id});
  const fresh=(await memory(c,'remember',{text:a.summary})).saved;
  await c.close();
  const again=open();
  assert.deepEqual((await memory(again,'recall',{query:a.summary})).memories.map(m=>m.id),[fresh.id]);
  assert.equal((await memory(again,'as_of',{id:a.id,at:a.recordedAt})).active,false);
});

test('sharing disabled while a manual reflection is waiting prevents publication',async t=>{
  const entered=Promise.withResolvers(),resume=Promise.withResolvers();
  const {open}=await fixture(t,async res=>{entered.resolve();await resume.promise;answer(res,JSON.stringify({action:'say',text:'你好'}))});
  const c=open(), pending=think(c);
  await entered.promise;
  await c.call({op:'autonomy',session:'a',seconds:0,sharing:false});
  resume.resolve();
  assert.equal((await pending).action,'silent');
  assert.deepEqual((await history(c)).turns,[]);
});

test('a completed project remains available after restart until its verified result is shared',async t=>{
  let action={action:'pursue',title:'速写',progress:'练习了逆光构图',next:'',status:'done'};
  const {open,requests}=await fixture(t,res=>answer(res,JSON.stringify(action)));
  let c=open();
  const {projectId}=await think(c);
  await c.close();c=open();action={action:'silent'};await think(c);
  const ctx=savedContext(requests.at(-1));
  assert.equal(ctx.frontier.completedProjects[0].id,projectId);
  const src=ctx.shareSources.find(v=>v.id===projectId);
  action={action:'share',text:'我练习了逆光构图。',evidence:src.key,quote:src.excerpt};
  assert.equal((await think(c)).reply,action.text);
  action={action:'silent'};await think(c);
  assert.ok(!savedContext(requests.at(-1)).shareSources.some(v=>v.id===projectId));
});

test('social speech skips review while cited drafts fail closed on rejection or a mismatched key',async t=>{
  let action={action:'pursue',title:'摄影',progress:'比较不同光线',next:'构图'};
  const decisions=[{verdict:'withhold'},{verdict:'supported',sourceKey:'wrong'}];
  const {open,requests,reviews}=await fixture(t,res=>answer(res,JSON.stringify(action)),()=>decisions.shift());
  const c=open();await think(c);
  action={action:'silent',reason:'rest'};
  assert.equal((await think(c)).reason,'rest');
  const src=savedContext(requests.at(-1)).shareSources[0];
  action={action:'share',evidence:src.key,text:'你承诺给我买相机',quote:'光'};
  assert.equal((await think(c)).action,'silent');
  assert.equal(reviews[0].source.speaker,'assistant');
  assert.equal(reviews[0].source.excerpt,'比较不同光线');
  assert.equal(reviews[0].source.quote,'光');
  assert.equal((await think(c)).action,'silent');
  assert.equal(reviews.length,2);
  action={action:'say',text:'你好呀'};
  assert.equal((await think(c)).reply,action.text);
  assert.equal(reviews.length,2);
  assert.deepEqual((await history(c)).turns.map(t=>t.reply),[action.text]);
});

test('rest mode excludes unobserved time between two process observations',async t=>{
  const {open,requests,root}=await fixture(t,res=>answer(res,'收到'));
  let c=open();
  await c.call({op:'autonomy',session:'desktop',sleeping:true});
  await c.call(chat('休息','desktop'));await c.close();
  const {DatabaseSync}=await import('node:sqlite');
  const db=new DatabaseSync(join(root,'dialogue.sqlite3'));
  db.exec("UPDATE life_clock SET seen=unixepoch()-259200; UPDATE routine SET started=unixepoch()-259250 WHERE kind='rest'");
  db.close();c=open();
  await c.call({op:'autonomy',session:'desktop',sleeping:false});
  await c.call(chat('回来了','desktop'));
  const ctx=savedContext(requests.at(-1));
  assert.ok(ctx.runtimeObservations.unobservedSecondsBeforeOpen>=259200);
  const gap=ctx.routine.intervals.find(v=>v.activity==='unobserved');
  assert.ok(gap.end && gap.start);
  const rest=ctx.routine.intervals.filter(v=>v.activity==='rest');
  assert.ok(rest.some(v=>v.end===gap.start));
  assert.ok(rest.some(v=>v.start===gap.end));
});

test('verified snapshots preserve later withdrawals and restore only to a new profile', async t => {
  const {open, root} = await fixture(t, res=>answer(res,'ok'));
  const core = open();
  await memory(core,'persona',{text:'identity A'});
  const first=(await memory(core,'remember',{text:'old preference'})).saved;
  const {name}=await core.call({op:'snapshot'});
  assert.ok((await core.call({op:'snapshots'})).includes(name));
  await memory(core,'persona',{text:'identity B'});
  assert.equal((await core.call({op:'persona_history'}))[0].text,'identity A');
  const corrected=(await memory(core,'remember',{text:'new preference',supersedes:first.id})).saved;
  const versions=await memory(core,'versions',{id:corrected.id});
  assert.deepEqual(versions.map(x=>x.summary),['new preference','old preference']);
  const reverted=(await memory(core,'remember',{text:versions[1].summary,supersedes:corrected.id})).saved;
  assert.equal((await memory(core,'recall',{query:'old preference'})).memories[0].id,reverted.id);
  await memory(core,'forget',{id:reverted.id});
  await assert.rejects(memory(core,'versions',{id:reverted.id}),/inactive_memory/);
  await assert.rejects(core.call({op:'restore_snapshot',name:'../aka.sqlite3'}),/unknown_snapshot/);
  const {directory}=await core.call({op:'restore_snapshot',name});
  assert.notEqual(directory,root);
  const restored=openCore(exe,directory);
  try {
    assert.deepEqual((await memory(restored,'recall',{query:'preference'})).memories,[]);
    const identity=async c=>(await c.snapshot()).documents.find(d=>d.key==='workspace/CONSTITUTION.md').text;
    assert.equal(await identity(core),'identity B');
    assert.equal(await identity(restored),'identity A');
  } finally {await restored.close();}
  const {writeFileSync}=await import('node:fs');
  writeFileSync(join(root,'memory-snapshots',name),'broken');
  await assert.rejects(core.call({op:'restore_snapshot',name}),/snapshot_failed/);
});

test('private project work persists across days, shares require matching evidence and are deduplicated', async t=>{
  let decision={action:'pursue',title:'摄影',progress:'比较了两种取景思路',next:'研究光线'};
  const {open,root,requests}=await fixture(t,(res)=>answer(res,JSON.stringify(decision)));
  let core=open();
  const reflect=()=>core.call({op:'think',session:'desktop'});
  const sharing=sharing=>core.call({op:'autonomy',session:'desktop',sharing});
  await sharing(false);
  const {projectId}=await reflect();
  assert.ok(projectId);
  decision={action:'say',text:'打招呼'};
  assert.equal((await reflect()).action,'silent');
  assert.equal((await history(core,'desktop')).turns.length,0);
  await core.close();
  const {DatabaseSync}=await import('node:sqlite');
  const db=new DatabaseSync(join(root,'dialogue.sqlite3'));
  db.exec("UPDATE life_clock SET seen=unixepoch()-259200;UPDATE life_reflection SET finished=NULL,outcome=NULL");
  db.close();
  core=open();
  await sharing(true);
  decision={action:'pursue',id:projectId,title:'摄影',progress:'整理了顺光和逆光的差异',next:'试试侧光'};
  assert.equal((await reflect()).projectId,projectId);
  const before=savedContext(requests.at(-1));
  assert.ok(before.runtimeObservations.unobservedSecondsBeforeOpen>=259200);
  assert.equal(before.runtimeObservations.lastBackgroundAttempt.finishedAtUnix,null);
  assert.equal(before.frontier.projects[0].nextStep,'研究光线');
  decision={action:'share',text:'伪造的分享',evidence:'unknown',quote:'猜测'};
  assert.equal((await reflect()).action,'silent');
  const src=savedContext(requests.at(-1)).shareSources.find(s=>s.id===projectId);
  assert.equal(src.excerpt,'整理了顺光和逆光的差异');
  decision={...decision,evidence:src.key};
  assert.equal((await reflect()).action,'silent');
  decision={...decision,quote:'顺光和逆光',text:'你喜欢哪种光线？'};
  assert.equal((await reflect()).reply,decision.text);
  await core.close();
  core=open();
  decision.text='再换一种措辞';
  assert.equal((await reflect()).action,'silent');
  assert.deepEqual((await history(core,'desktop')).turns.map(v=>v.reply),['你喜欢哪种光线？']);
  assert.equal((await core.call({op:'snapshots'})).some(s=>s.endsWith('-daily.sqlite3')),true);
});

test('relationship shares use a live shared intention and stop after it closes', async t => {
  let decision={action:'silent'};
  const {open,requests}=await fixture(t,res=>answer(res,JSON.stringify(decision)));
  const core=open();
  const plan=(await memory(core,'plan',{kind:'shared',text:'约好分享游记'})).saved;
  await think(core);
  const item=savedContext(requests.at(-1)).shareSources.find(v=>v.kind==='intention');
  assert.equal(item.id,plan.id);
  decision={action:'share',evidence:item.key,quote:'分享游记',text:'要一起看看游记吗？'};
  await memory(core,'update',{id:plan.id,status:'done'});
  assert.equal((await think(core)).action,'silent');
  assert.deepEqual((await history(core)).turns,[]);
});

test('private reflection refuses tools outside its declared scope even when the model requests them',async t=>{
  const {open,requests}=await fixture(t,(res,_,n)=>{
    if(n>1)return answer(res,JSON.stringify({action:'silent'}));
    res.setHeader('Content-Type','application/json');
    res.end(JSON.stringify({choices:[{finish_reason:'tool_calls',message:{role:'assistant',content:null,
      tool_calls:[{id:'mount',type:'function',function:{name:'tools_mount',arguments:'{"groups":["browser"]}'}}]}}]}));
  });
  const old=process.env.AKA_AGENT_TOOLS;
  process.env.AKA_AGENT_TOOLS='1';
  let core;
  try{core=open();}finally{if(old==null)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old;}
  assert.equal((await think(core)).action,'silent');
  assert.ok(requests[0].body.tools.some(t=>t.function.name==='project_update'));
  assert.ok(!requests[0].body.tools.some(t=>t.function.name==='tools_mount'));
  assert.equal(JSON.parse(requests[1].body.messages.at(-1).content).error,'private_reflection_only');
});

test('transcript spans recent windows, stays session-local and clears on request', async t => {
  const { open } = await fixture(t, (res, _, n) => answer(res, '答' + n));
  const client = open();
  for (let i = 0; i < 26; i++) await client.call(chat('原话' + i));
  assert.equal((await history(client)).turns.length, 24);
  await client.close();
  const next = open();
  const query = (filter, session = 'a') => next.call({ op:'transcript', session, filter });
  const first = await query({ role:'user' });
  assert.equal(first.messages.length, 25);
  const last = await query({ role:'user', offset:first.nextOffset });
  assert.deepEqual(last.messages.map(m => m.text), ['原话0']);
  const { id, ts } = last.messages[0];
  assert.ok(ts);
  assert.equal((await query({ id })).messages[0].text, '原话0');
  assert.deepEqual((await query({}, 'b')).messages, []);
  await next.call({ op:'clear', session:'a', revision:(await history(next)).revision });
  assert.deepEqual((await query({})).messages, []);
});

test('only requested archive excerpts reach the model and local clear preserves Coop', async t => {
  const { DatabaseSync } = await import('node:sqlite');
  const filter = { source:'coop', since:'2025-03-08', until:'2025-03-08', query:'晴天', role:'user' };
  const { open, requests, root } = await fixture(t, (res, _, n) => answer(res, n === 1 ?
    JSON.stringify({ memory_request:{ op:'history_search', ...filter } }) :
    JSON.stringify({ reply:'查到了', memory:{ summary:'散步约定', messageId:'k', quote:'晴天去散步' } })));
  const db = new DatabaseSync(join(root, 'coop-history.sqlite3'));
  db.exec(`CREATE TABLE batch(complete INTEGER); INSERT INTO batch VALUES(1);
    CREATE TABLE messages(seq INTEGER PRIMARY KEY,key TEXT,role TEXT,ts TEXT,text TEXT,images INTEGER,cursor INTEGER);
    INSERT INTO messages VALUES(1,'k','user','2025-03-08T11:00:00+08:00','晴天去散步',0,10),
    (2,'r','assistant','2025-03-08T11:01:00+08:00','晴天去爬山',0,11);`);
  db.close();
  const client = open();
  await client.call(chat('还记得当时说过什么吗', 'desktop'));
  assert.ok(!JSON.stringify(requests[0]).includes('晴天去散步'));
  assert.deepEqual(savedContext(requests[1]).lookups[0].coop.messages.map(m => m.text), ['晴天去散步']);
  await client.call({ op:'clear', session:'desktop', revision:1 });
  const cmd = { op:'transcript', session:'desktop', filter:{ ...filter, cursor:10 } };
  const [item] = (await memory(client,'recall',{ query:'散步约定' })).memories;
  assert.equal(item.source.origin, 'coop');
  assert.equal(item.source.quote, '晴天去散步');
  assert.equal((await client.call(cmd)).messages[0].id, item.source.messageId);
  await assert.rejects(client.call({ ...cmd, session:'a' }), /invalid_history_source/);
});

test('interjections pass the actual words to the model in order and discard obsolete replies', async t => {
  const first = Promise.withResolvers(), second = Promise.withResolvers();
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n === 1) return first.resolve();
    if (n === 2) return second.resolve();
    answer(res, '好的');
  });
  const client = open();
  const send = text => client.call({ op: 'interject', session: 'a', text });
  const a = assert.rejects(send('找个吃饭的地方'), /interrupted/);
  await first.promise;
  const b = assert.rejects(send('别太辣'), /interrupted/);
  await second.promise;
  assert.equal((await send('先不找了，换个话题吧')).reply, '好的');
  await Promise.all([a,b]);
  assert.deepEqual(savedContext(requests[2]).interruptedTurns.map(q => q.text), ['找个吃饭的地方','别太辣']);
  assert.equal(requests[2].body.messages.at(-1).content, '先不找了，换个话题吧');
  const turns = (await history(client)).turns;
  assert.equal(turns.length, 1);
  const page = await client.call({ op:'transcript', session:'a', filter:{} });
  assert.deepEqual(page.messages.map(m => m.text), ['好的','先不找了，换个话题吧','别太辣','找个吃饭的地方']);
  assert.deepEqual(turns[0].text.split('\n'), ['找个吃饭的地方','别太辣','先不找了，换个话题吧']);
  await send('继续');
  assert.equal(savedContext(requests[3]).interruptedTurns, undefined);
});

test('pause survives restart without automatically repeating work, stays local and respects clear', async t => {
  const first = Promise.withResolvers(), again = Promise.withResolvers();
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n === 1) return first.resolve();
    if (n === 4) return again.resolve();
    answer(res, '好');
  });
  const client = open();
  const a = assert.rejects(client.call(chat('等会再聊')), /paused/);
  await first.promise;
  assert.equal((await client.call({ op:'pause',session:'other' })).paused,false);
  assert.equal((await client.call({ op:'pause',session:'a' })).paused,true);
  await a;
  await client.close();
  const next=open();
  await next.call(chat('你好','b'));
  assert.equal(savedContext(requests[1]).interruptedTurns,undefined);
  await next.call(chat('接着刚才的'));
  assert.equal(savedContext(requests[2]).interruptedTurns[0].text,'等会再聊');
  const b=assert.rejects(next.call(chat('未完成')), /paused/);
  await again.promise;
  await next.call({ op:'pause',session:'a' });
  await b;
  await next.call({op:'clear',session:'a',revision:1});
  await next.call(chat('你好'));
  assert.equal(savedContext(requests[4]).interruptedTurns,undefined);
});

test('open topics follow the conversation across trimming, a pause and restart until individually closed', async t => {
  const quotes = [{ user: '今天有个趣事', assistant: '发生什么了？' }, { user: '画还没画完' }];
  const { open, requests } = await fixture(t, (res, body, n) => {
    const text = body.messages.at(-1).content;
    if (n === 1) {
      const packet = JSON.stringify({ reply: '发生什么了？', topics: { open: quotes } });
      res.writeHead(200, { 'Content-Type': 'text/event-stream' });
      return res.end(delta(packet.slice(0, 4)) + delta(packet.slice(4)) + 'data: [DONE]\n\n');
    }
    if (text === '趣事不聊了') {
      const { openTopics } = savedContext({ body });
      return answer(res, JSON.stringify({ reply: '好呀。', topics: { close: [openTopics[0].id] } }));
    }
    answer(res, '好');
  });
  const client = open(), parts = [];
  await client.call(stream('今天有个趣事，画还没画完'), { onDelta: s => parts.push(s) });
  assert.deepEqual(parts, ['发生什么了？']);
  for (let i = 0; i < 25; i++) await client.call(chat('换个话题' + i));
  assert.ok(!JSON.stringify(await history(client)).includes('趣事'));
  assert.deepEqual((await client.snapshot()).documents, []);
  await client.close();
  const next = open();
  await next.call(chat('你好', 'other'));
  assert.equal(savedContext(requests.at(-1)).openTopics, undefined);
  await next.call(chat('趣事不聊了'));
  const before = savedContext(requests.at(-1)).openTopics;
  assert.deepEqual(before.map(t => t.quotes), quotes);
  assert.ok(before.every(t => Number.isFinite(Date.parse(t.at))));
  await next.call(chat('继续'));
  assert.deepEqual(savedContext(requests.at(-1)).openTopics, [before[1]]);
  await next.call({ op: 'clear', session: 'a', revision: (await history(next)).revision });
  await next.call(chat('重新开始'));
  assert.equal(savedContext(requests.at(-1)).openTopics, undefined);
});

test('topic and memory writes share the turn and respect withdrawal', async t => {
  const quote = '想聊一聊那本书';
  const { open, requests } = await fixture(t, (res, _, n) => answer(res, n === 1
    ? JSON.stringify({ reply: '好呀', topics: { open: [{ user: quote }] }, memory: { summary: quote, quote } })
    : '好'));
  const client = open();
  const result = await client.call(chat(quote));
  await client.call(chat('然后呢'));
  assert.equal(savedContext(requests.at(-1)).openTopics[0].quotes.user, quote);
  await memory(client, 'forget', { id: result.memory.id });
  await client.call(chat('换个话题'));
  assert.equal(savedContext(requests.at(-1)).openTopics, undefined);
});

test('routine keeps overlapping rest and movement and gives the next message the direct reply gap', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const session = 'desktop';
  const now = Math.floor(Date.now() / 1000);
  const day = new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10);
  await client.call({ op: 'autonomy', session, sleeping: true });
  await client.call({ op: 'walk', session, started: now - 10, ended: now, running: false });
  await client.call({ op: 'autonomy', session, sleeping: false });
  await client.call(chat('first', session));
  await client.close();
  const next = open();
  await next.call({ op: 'desktop', session, text: 'touch' });
  await next.call(chat('second', session));
  const read = i => savedContext(requests[i]).routine;
  assert.equal(read(0).secondsSinceLastDirectReply, undefined);
  assert.equal(read(1).newUserMessage, false);
  assert.equal(read(2).newUserMessage, true);
  assert.ok(read(2).secondsSinceLastDirectReply >= 0);
  const { intervals } = await next.call({ op: 'routine', session, day });
  assert.ok(intervals.some(i => i.activity === 'rest' && i.end));
  assert.ok(intervals.some(i => i.activity === 'walk'));
  assert.ok(intervals.every(i => Object.keys(i).sort().join() === 'activity,end,start'));
});

test('FIFO turns use the preceding completed reply and survive a host restart outside Memory', async t => {
  const { open, root, requests, model } = await fixture(t, (res, _, n) => answer(res, '回答' + n));
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [{ key: 'workspace/secret.md', text: 'private' }] });
  const results = await Promise.all([client.call(chat('一')), client.call(chat('二'))]);
  assert.deepEqual(results.map(r => r.reply), ['回答1', '回答2']);
  const system = requests[1].body.messages[0].content;
  assert.ok(system.startsWith(model.prompt));
  assert.ok(system.includes('"memory"'));
  assert.deepEqual(requests[1], {
    method: 'POST', url: '/api/chat/completions', auth: 'Bearer ' + model.apiKey,
    body: { model: model.name, stream: false, messages: [
      { role: 'system', content: system }, { role: 'user', content: '一' },
      { role: 'assistant', content: '回答1' }, { role: 'user', content: '二' },
    ] },
  });
  assert.equal(await client.close(), 0);
  const next = open();
  assert.equal((await history(next)).turns.length, 2);
  assert.equal((await history(next, 'b')).turns.length, 0);
  await next.call({ op: 'desktop', session: 'a', text: 'pet tapped' });
  assert.equal(requests[2].body.messages.length, 6);
  assert.deepEqual(requests[2].body.messages.at(-1), {
    role: 'user', name: 'desktop_event', content: '{"observation":"pet tapped"}',
  });
  assert.equal((await history(next)).turns.at(-1).source, 'desktop');
  assert.deepEqual((await next.snapshot()).documents, [{ key: 'workspace/secret.md', text: 'private' }]);
  assert.equal(readFileSync(join(root, 'dialogue.sqlite3')).includes(model.apiKey), false);
  assert.equal(readFileSync(join(root, 'aka.sqlite3')).includes('pet tapped'), false);
  await assert.rejects(next.call({ op: 'clear', session: 'a', revision: 1 }), /session_conflict/);
  await next.call({ op: 'clear', session: 'a', revision: 3 });
  assert.deepEqual((await history(next)).turns, []);
});

test('SSE split inside UTF-8 only forwards visible deltas and commits after DONE', async t => {
  const resume = Promise.withResolvers();
  const seen = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write(': keepalive\n\ndata: {"choices":[{"delta":{"reasoning_content":"hidden"}}]}\n\n');
    const first = Buffer.from(delta('早'));
    const cut = first.indexOf('早') + 1;
    res.write(first.subarray(0, cut));
    await setImmediate();
    res.write(first.subarray(cut));
    await resume.promise;
    res.end(delta('安🌙') + 'data: [DONE]\n\n');
  });
  const client = open();
  const parts = [];
  const reply = client.call(stream('你好'), { onDelta(part) { parts.push(part); seen.resolve(); } });
  await seen.promise;
  assert.deepEqual((await history(client)).turns, []);
  resume.resolve();
  assert.equal((await reply).reply, '早安🌙');
  assert.deepEqual(parts, ['早', '安🌙']);
  assert.equal((await history(client)).turns[0].reply, '早安🌙');
});

test('cancel active and queued turns without blocking controls or poisoning history', async t => {
  const started = Promise.withResolvers();
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n === 1) started.resolve();
    else answer(res, 'recovered');
  });
  const client = open();
  const a = new AbortController(), b = new AbortController();
  const active = assert.rejects(client.call(chat('waiting'), { signal: a.signal }), /cancelled/);
  await started.promise;
  const queued = assert.rejects(client.call(chat('queued'), { signal: b.signal }), /cancelled/);
  const state = await client.call({ op: 'runtime' });
  assert.equal(state.queued, 1);
  assert.equal((await client.call({ op: 'status' })).count, 0);
  await assert.rejects(client.call({ op: 'clear', session: 'a', revision: 0 }), /session_busy/);
  b.abort();
  await queued;
  a.abort();
  await active;
  assert.equal((await client.call(chat('retry'))).reply, 'recovered');
  assert.equal(requests.length, 2);
  assert.equal(requests[1].body.messages.length, 2);
});

test('stream truncation, rejected requests and bad JSON leave no partial history', async t => {
  const { open } = await fixture(t, (res, _, n) => {
    if (n === 1) res.writeHead(200, { 'Content-Type': 'text/event-stream' }).end(delta('partial'));
    else if (n === 2) res.writeHead(401).end('sensitive detail');
    else if (n === 3) res.writeHead(429).end();
    else if (n === 4) res.writeHead(302, { Location: '/must-not-follow' }).end();
    else if (n === 5) res.end('{');
    else answer(res, 'complete');
  });
  const client = open();
  for (const message of ['incomplete_model_response', 'model_auth_failed', 'model_rate_limited',
    'model_request_rejected', 'invalid_model_response']) {
    await assert.rejects(client.call(stream('hello')), { message });
  }
  assert.deepEqual((await history(client)).turns, []);
  assert.equal((await client.call(chat('again'))).reply, 'complete');
});

test('another process cannot resurrect cleared history with a late reply', async t => {
  const started = Promise.withResolvers(), resume = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    started.resolve();
    await resume.promise;
    answer(res, 'late');
  });
  const a = open(), b = open();
  const late = assert.rejects(a.call(chat('hello')), /session_conflict/);
  await started.promise;
  await b.call({ op: 'clear', session: 'a', revision: 0 });
  resume.resolve();
  await late;
  assert.deepEqual((await history(a)).turns, []);
});

test('missing configuration keeps Memory available and never sends input', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'unexpected'));
  const client = open({});
  assert.equal((await client.call({ op: 'runtime' })).configured, false);
  await assert.rejects(client.call(chat('hello')), /model_not_configured/);
  assert.equal((await client.snapshot()).revision, 0);
  assert.equal(requests.length, 0);
});

test('terminal accepts plain text and uses its own session without a desktop host', async t => {
  const { root, model, requests } = await fixture(t, (res, body) => answer(res, body.messages.at(-1).content + '！'));
  const child = spawn(exe, ['--data-dir', root, '--chat'], {
    cwd: root, windowsHide: true, env: { ...process.env, AKA_MODEL_URL: model.url,
      AKA_MODEL: model.name, AKA_API_KEY: '', AKA_SYSTEM_PROMPT: '' },
  });
  const output = [];
  child.stdout.on('data', b => output.push(b));
  const closed = once(child, 'close');
  child.stdin.end('你好\n早安\n');
  assert.equal((await closed)[0], 0);
  assert.equal(Buffer.concat(output).toString().replaceAll('\r', ''), '你好！\n早安！\n');
  assert.equal(requests[1].body.messages[2].content, '你好！');
  assert.equal(requests[0].auth, undefined);
});

const memory = (client, action, props = {}) => client.call({ op: 'memory', action, ...props });
const think = client => client.call({ op: 'think', session: 'a' });
const savedContext = req => {
  const system = req.body.messages.find(m => m.role === 'system')?.content || '';
  const match = /<memory_context>\n([\s\S]*?)\n<\/memory_context>/.exec(system);
  return match ? JSON.parse(match[1]) : {};
};
const document = (key, value) => ({ key, text: typeof value === 'string' ? value : JSON.stringify(value) });

test('retrieval selects the latest applied persona, valid events and only active intentions', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2020-01-01T00:00:00.000Z';
  const event = (id, extra) => document('workspace/ueca/events/' + id + '.json', {
    id, summary: '散步 ' + id, recordedAt, verification: 'unverified', ...extra,
  });
  const plan = (id,status) => ({ id, status, createdAt: recordedAt, updatedAt: recordedAt, kind: 'shared', summary: 'plan ' + id });
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/CONSTITUTION.md', '测试性格'),
    document('workspace/PARTNER.md', '测试伙伴'),
    document('prompts/ORIENTATION.md', 'orientation'),
    document('workspace/ueca/schema-version.json', { version: 1 }),
    document('workspace/ueca/personality/version-2.json', { version: 2, text: 'old' }),
    document('workspace/ueca/personality/version-10.json', { version: 10, text: 'current' }),
    document('workspace/ueca/personality/proposal-secret.json', { text: 'private' }),
    document('intentions.json', { next: 5, intentions: [
      plan('i1','active'), plan('i2','paused'), plan('i3','done'), plan('i4','dropped'),
    ] }),
    event('past', { invalidAt: '2021-01-02T01:00:00+08:00' }),
    event('future', { validAt: '2099-01-01T00:00:00Z' }),
    event('a', {}), event('b', { supersedes: 'a', source: { userQuote: 'private' } }),
    event('c', {}), event('d', { supersedes: 'c', retracted: true }),
    event('e', {}), event('f', { conflictsWith: 'e' }), event('g', { summary: '无关' }),
  ] });
  await client.call(chat('一起散步吗？'));
  const ctx = savedContext(requests[0]);
  assert.equal(ctx.persona, '测试性格');
  assert.equal(ctx.traits, 'current');
  assert.equal(ctx.partner, '测试伙伴');
  assert.equal(ctx.orientation, 'orientation');
  assert.deepEqual(ctx.memories.map(m => m.id), ['b']);
  assert.deepEqual(ctx.intentions.map(p => p.id), ['i1']);
  assert.ok(!JSON.stringify(requests[0].body).includes('private'));
  await memory(client,'forget',{id:'f'});
  assert.deepEqual((await memory(client,'recall',{query:'散步'})).memories.map(m => m.id).sort(), ['b','e']);
  assert.equal((await memory(client,'plan',{text:'next'})).saved.id, 'i5');
});

test('correction, withdrawal and persona refresh cross processes without altering history', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open(), other = open();
  await memory(client,'persona',{text:'温柔'});
  const first = await memory(client,'remember',{text:'喜欢红茶'});
  assert.deepEqual((await memory(other,'recall',{query:'茶'})).memories.map(m => m.id),[first.saved.id]);
  await other.call(chat('红茶'));
  assert.equal(savedContext(requests[0]).memories[0].summary, '喜欢红茶');
  const correction = await memory(client,'remember',{text:'更喜欢绿茶',supersedes:first.saved.id});
  await memory(client,'persona',{text:'沉静'});
  await other.call(chat('红茶还是绿茶？','b'));
  const ctx = savedContext(requests[1]);
  assert.equal(ctx.persona, '沉静');
  assert.deepEqual(ctx.memories.map(f => f.summary), ['更喜欢绿茶']);
  await assert.rejects(memory(client,'forget',{id:first.saved.id}),/inactive_memory/);
  await memory(client,'forget',{id:correction.saved.id});
  assert.deepEqual((await memory(other,'recall',{query:'绿茶'})).memories, []);
  assert.equal((await history(other)).turns.length, 1);
  assert.equal((await other.snapshot()).documents.filter(d => d.key.includes('events/')).length, 3);
});

test('paused plans survive restart, closed plans stay closed and limits are atomic', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const plan = await memory(client,'plan',{text:'散步', kind:'shared'});
  const id = plan.saved.id;
  await memory(client,'update',{id,status:'paused',note:'下雨'});
  await client.close();
  const next = open();
  const restored = (await memory(next,'plans')).intentions[0];
  assert.equal(restored.status,'paused');
  assert.equal(restored.note,'下雨');
  for (let i=0; i<5; i++) await memory(next,'plan',{text:'task '+i});
  await assert.rejects(memory(next,'update',{id,status:'active'}),/intention_limit/);
  await memory(next,'update',{id:'i2',status:'dropped'});
  await memory(next,'update',{id,status:'active'});
  await memory(next,'update',{id,status:'done'});
  await assert.rejects(memory(next,'update',{id,status:'active'}),/intention_closed/);
  assert.equal((await memory(next,'plans')).intentions[0].status,'done');
});

test('idle decisions are bounded, optional and private, with no invented user turn', async t => {
  const actions = [
    {action:'silent'}, {action:'remember',text:'偏好绿茶'}, {action:'plan',text:'练字'},
    {action:'say',text:'一起喝杯茶吗？'}, {action:'say',text:'一起喝杯茶吗？'},
    {action:'persona',text:'overwrite'}, {action:'forget',id:'any'}, {action:'silent',extra:'private'},
  ];
  const { open, requests } = await fixture(t, (res,_,n) => answer(res, JSON.stringify(actions[n-1])));
  const client = open();
  assert.equal((await client.call({op:'runtime'})).autonomySeconds,0);
  await assert.rejects(client.call({op:'autonomy',session:'a',seconds:1}),/invalid_interval/);
  assert.equal((await think(client)).action,'silent');
  assert.equal((await think(client)).saved.verification,'inferred');
  assert.equal((await think(client)).saved.kind,'personal');
  assert.deepEqual((await history(client)).turns,[]);
  assert.equal((await think(client)).reply,'一起喝杯茶吗？');
  assert.equal((await think(client)).action,'silent');
  assert.equal(savedContext(requests[3]).intentions[0].summary,'练字');
  assert.equal(requests[4].body.messages.filter(m => m.role==='assistant').length,1);
  assert.equal((await history(client)).turns.length,1);
  for (let i=0;i<3;i++) await assert.rejects(think(client),/invalid_reflection/);
  assert.equal((await client.call({op:'status'})).revision,2);
});

test('an obsolete reflection cannot save a memory after a concurrent edit', async t => {
  const started = Promise.withResolvers(), resume = Promise.withResolvers();
  const { open } = await fixture(t, async res => {
    started.resolve();
    await resume.promise;
    answer(res, '{"action":"remember","text":"obsolete"}');
  });
  const client = open();
  const pending = assert.rejects(think(client),/revision_conflict/);
  await started.promise;
  await memory(client,'persona',{text:'new'});
  resume.resolve();
  await pending;
  assert.deepEqual((await memory(client,'recall',{query:''})).memories,[]);
});

test('a streamed lookup can expand terms and read a source without leaking requests into history', async t => {
  const { open, requests } = await fixture(t, (res, _, n) => {
    const lookup = n === 1 ? { op: 'search', query: 'fabric', relatedQueries: ['linen'] }
      : { op: 'read', path: 'workspace/craft.md', line: 1 };
    const reply = n < 3 ? JSON.stringify({ memory_request: lookup }) : '靛蓝';
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    res.end(delta(reply.slice(0, 1)) + delta(reply.slice(1)) + 'data: [DONE]\n\n');
  });
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/CONSTITUTION.md', '有耐心'),
    document('workspace/craft.md', 'linen\n选了靛蓝。'),
  ] });
  const parts = [];
  const result = await client.call(stream('我们挑了哪种布料？'), { onDelta: s => parts.push(s) });
  assert.equal(result.reply, '靛蓝');
  assert.equal(parts.join(''), result.reply);
  assert.deepEqual(savedContext(requests[0]).notes, []);
  const search = savedContext(requests[1]).lookups[0];
  assert.equal(search.notes[0].sources[0].path, 'workspace/craft.md');
  const read = savedContext(requests[2]).lookups[1];
  assert.equal(read.passages[1].summary, '选了靛蓝。');
  assert.deepEqual((await history(client)).turns.map(row => row.reply), ['靛蓝']);
});

test('repeated model reads are bounded and cannot write or open arbitrary paths', async t => {
  const { open, requests } = await fixture(t, res =>
    answer(res, JSON.stringify({ memory_request: { op: 'read', path: '../secret.md', line: 1 } })));
  const client = open();
  await memory(client, 'persona', { text: '安静' });
  const before = await client.snapshot();
  await assert.rejects(client.call(chat('查一下')), /memory_read_limit/);
  assert.equal(requests.length, 3);
  assert.equal(savedContext(requests[1]).lookups[0].error, 'source_unavailable');
  assert.deepEqual(await client.snapshot(), before);
  assert.deepEqual((await history(client)).turns, []);
});

test('dated notes retain conflicting sources, collapse copies and keep expired and operational data out', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const note = '## 2025-01-01\n山茶花';
  const docs = [
    document('workspace/log/2024-12.md', '## 2024-12-31\n山茶花'),
    document('workspace/partner/plant.md', note),
    document('workspace/handoffs/2025-01-01T00-12-00Z.md', '[23:59] [typed] user: 旧年\n[00:01] [typed] user: 新年\n[调用] 机密\n[回执] 机密'),
    document('workspace/notebook.md', '山茶花'),
    document('workspace/archive/persona/CONSTITUTION.md', '山茶花旧身份'),
    document('workspace/ueca/other.md', '山茶花内部状态'),
    document('workspace/old.md', '---\ninvalid_at: 2020-01-01T00:00:00Z\n---\n山茶花已过期'),
  ];
  await client.call({ op: 'write', revision: 0, documents: docs });
  const search = props => memory(client, 'lookup', { request: { op: 'search', ...props } });
  const { notes } = await search({ query: '山茶花' });
  assert.equal(notes.length, 1);
  assert.deepEqual(notes[0].sources.map(s => s.date).sort(), ['2024-12-31', '2025-01-01', null]);
  const dated = await search({ since: '2025-01-01', until: '2025-01-01', scope: 'partner' });
  assert.equal(dated.notes[0].sources.length, 1);
  assert.equal(dated.notes[0].sources[0].line, 2);
  await assert.rejects(search({ since: '2025-02-29' }), /invalid_date/);
  await assert.rejects(search({ relatedQueries: ['a','b','c','d'] }), /invalid_search/);
  const read = (path, line) => memory(client, 'lookup', { request: { op: 'read', path, line } });
  const handoff = await read(docs[2].key, 1);
  assert.equal(handoff.passages.length, 2);
  assert.ok(!JSON.stringify(handoff).includes('机密'));
  assert.equal(handoff.passages[0].sources[0].dateBasis, 'inferred');
  assert.notEqual(handoff.passages[0].sources[0].date, handoff.passages[1].sources[0].date);
  assert.equal((await read('workspace/old.md', 4)).error, 'source_unavailable');
  await client.call({ op: 'write', revision: 1, documents: [document(docs[1].key, '茉莉')] });
  assert.deepEqual((await search({ scope: 'partner', query: '山茶花' })).notes, []);
});

test('desktop observations and correction links remain separately searchable', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2020-01-01T00:00:00Z';
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/ueca/events/window.json', { id: 'window', recordedAt, summary: '前台窗口覆盖屏幕',
      source: { type: 'coopanion.desktop_display_changed', occurredAt: recordedAt } }),
  ] });
  assert.equal((await memory(client, 'recall', { query: '屏幕' })).memories[0].id, 'window');
  const original = (await memory(client, 'remember', { text: '下午四点见' })).saved;
  const changed = (await memory(client, 'remember', { text: '下午五点见', supersedes: original.id })).saved;
  const { chain } = await memory(client, 'lookup', { request: { op: 'chain', id: changed.id } });
  assert.deepEqual(new Set(chain.map(item => item.id)), new Set([original.id, changed.id]));
  assert.ok(!JSON.stringify(chain).includes(original.summary));
});

test('a new session receives dated preferences without replaying earlier replies or archived identity', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/partner/interaction-preferences.md', '## 2024-04-06 09:00\n请少用感叹号。\n## 2024-04-07 12:00\n先讲结论。'),
    document('workspace/archive/old/CONSTITUTION.md', '旧版身份'),
    document('workspace/credentials.txt', '保密内容'),
  ] });
  await client.call(chat('早安', 'new'));
  const ctx = savedContext(requests[0]);
  assert.deepEqual(ctx.preferences.map(p => p.summary), ['先讲结论。','请少用感叹号。']);
  assert.ok(!JSON.stringify(ctx).includes('旧版身份'));
  const result = await memory(client, 'lookup', { request: { op: 'read', path: 'workspace/credentials.txt', line: 1 } });
  assert.equal(result.error, 'source_unavailable');
});

test('desktop telemetry is tagged in the current turn and excluded from subsequent history', async t => {
  const { open, requests } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  await client.call(chat('[空间与体感感知: 2D位置: 任务栏]\n早安'));
  assert.equal(requests[0].body.messages.at(-1).content,
    '<desktop_observation>[空间与体感感知: 2D位置: 任务栏]</desktop_observation>\n早安');
  await client.call(chat('继续'));
  assert.equal(requests[1].body.messages.at(-3).content, '早安');
  assert.equal((await history(client)).turns[0].text, '早安');
});
test('a lone shared word in a long question needs corroboration or a narrower search', async t => {
  const { open } = await fixture(t, res => answer(res, 'ok'));
  const client = open();
  const recordedAt = '2021-04-03T11:00:00Z';
  await client.call({ op: 'write', revision: 0, documents: [
    document('workspace/outing.md', '公交车票'),
    document('workspace/ueca/events/old.json', { id: 'old', kind: 'discovery', recordedAt, summary: '窗口变化' }),
  ] });
  const query = '周末灯笼展的车票放在哪里';
  assert.deepEqual((await memory(client, 'recall', { query })).notes, []);
  const lookup = request => memory(client, 'lookup', { request: { op: 'search', ...request } });
  assert.equal((await lookup({ query, scope: 'notes' })).notes[0].summary, '公交车票');
  const range = { since: '2021-04-02', until: '2021-04-04' };
  assert.deepEqual((await lookup(range)).memories, []);
  assert.equal((await lookup({ ...range, scope: 'events' })).memories[0].id, 'old');
});

const selected = (memory, reply = '收到') => JSON.stringify({ reply, memory });
const sourceId = '42ef9023-2857-4f34-9114-063c1420c1d2';

test('A8 a selected turn survives trimming and restart without retaining ordinary turns in Memory', async t => {
  const quote = '周六一起去选蓝布';
  const record = { summary: '约定周六去布店', quote, partner: '偏爱蓝布', interest: '植物染色', pending: '先选纹样' };
  const { open, requests } = await fixture(t, (res, _, n) => {
    if (n !== 1) return answer(res, '好的');
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    res.end(delta('{"reply":') + delta(selected(record).slice(9)) + 'data: [DONE]\n\n');
  });
  const client = open(), parts = [];
  const input = { ...stream('[空间与体感感知: 任务栏]' + '\n' + quote + '，别忘了'), sourceId };
  const first = await client.call(input, { onDelta: s => parts.push(s) });
  assert.deepEqual(parts, ['收到']);
  assert.equal(first.memory.id, sourceId);
  assert.equal(first.memory.revision, 1);
  await assert.rejects(client.call(input), /source_already_recorded/);
  for (let i = 0; i < 25; i++) await client.call(chat('普通话题' + i));
  assert.equal((await history(client)).turns.length, 24);
  assert.ok(!JSON.stringify(await history(client)).includes(quote));
  await client.close();
  const next = open();
  await assert.rejects(next.call(input), /source_already_recorded/);
  const { revision, documents } = await next.snapshot();
  assert.equal(revision, 1);
  const event = JSON.parse(documents.find(d => d.key.endsWith(sourceId + '.json')).text);
  assert.equal(event.source.role, 'user');
  assert.equal(event.source.quote, quote);
  assert.equal(event.source.evidence, 'user_quote');
  assert.equal(event.source.turn, 1);
  assert.ok(!JSON.stringify(documents).includes('普通话题'));
  assert.ok(!JSON.stringify(documents).includes('任务栏'));
  for (const path of ['log/', 'handoffs/', 'partner/', 'interests/']) {
    assert.ok(documents.some(d => d.key.startsWith('workspace/' + path) && d.text.includes(sourceId)));
  }
  await next.call(chat('接着说吧', 'b'));
  const context = savedContext(requests.at(-1));
  assert.equal(context.handoffs[0].pending, record.pending);
  assert.ok(JSON.stringify(context.preferences).includes(record.partner));
  await next.call(chat('周六有什么约定？', 'b'));
  assert.equal(savedContext(requests.at(-1)).memories[0].source.quote, quote);
  await next.call({ op: 'clear', session: 'b', revision: 2 });
  assert.equal((await memory(next, 'recall', { query: quote })).memories[0].source.id, sourceId);
});

test('A9 correction and withdrawal hide linked passages, copied details, neighbors and old turns across hosts', async t => {
  const quote = '每周喝松针茶';
  const first = { summary: '周末茶会约定', quote, partner: '偏爱山野茶', pending: '找青瓷杯', interest: '采松针' };
  const second = { summary: '周末改喝乌龙', quote: '改喝乌龙', supersedes: sourceId, pending: '挑紫砂壶', partner: '现在喜欢乌龙' };
  const { open, requests } = await fixture(t, (res, _, n) => answer(res,
    n === 1 ? selected(first, '第一轮回执') : n === 2 ? selected(second, '第二轮回执') : '改成了另一种茶'));
  const client = open(), observer = open();
  await client.call({ ...chat(quote), sourceId });
  const old = (await memory(observer, 'recall', { query: quote })).memories[0];
  const path = 'workspace/log/' + old.source.occurredAt.slice(0, 7) + '.md';
  const read = (c, line) => memory(c, 'lookup', { request: { op: 'read', path, line } });
  assert.ok(JSON.stringify(await read(observer, 2)).includes(quote));
  await client.call({ op: 'write', revision: 1, documents: [
    document('workspace/PARTNER.md', first.partner + '\n保留此行'),
    document('workspace/notes.md', '旧副本 ' + first.summary),
    document('workspace/archive/old.txt', first.pending),
  ] });
  const updated = await client.call(chat('更正周末茶会约定，改喝乌龙'));
  assert.equal((await read(observer, 2)).error, 'line_unavailable');
  const nearby = JSON.stringify(await read(observer, 4));
  assert.ok(nearby.includes(second.summary) && !nearby.includes(quote));
  assert.equal((await memory(observer, 'as_of', { id: sourceId, at: old.source.occurredAt })).summary, first.summary);
  await observer.call(chat('茶会'));
  const after = JSON.stringify(requests.at(-1).body);
  for (const text of [...Object.values(first), '第一轮回执']) assert.ok(!after.includes(text), text);
  assert.ok(after.includes(second.summary) && after.includes('保留此行'));
  assert.ok(JSON.stringify(savedContext(requests.at(-1)).preferences).includes(second.partner));
  await memory(client, 'forget', { id: updated.memory.id });
  assert.equal((await read(observer, 4)).error, 'line_unavailable');
  await client.close();
  await observer.close();
  const restarted = open();
  await restarted.call(chat('茶会'));
  const final = JSON.stringify(requests.at(-1).body);
  for (const text of [...Object.values(first), second.quote, second.summary, second.pending, second.partner, '第二轮回执', '改成了另一种茶']) {
    assert.ok(!final.includes(text), text);
  }
  assert.ok(JSON.stringify(await history(restarted)).includes(quote));
  assert.equal((await memory(restarted, 'as_of', { id: sourceId, at: new Date().toISOString() })).active, false);
  assert.deepEqual((await memory(restarted, 'recall', { query: first.summary })).notes, []);
});

test('invalid quotations and a concurrent clear roll back both stores, then the same source can retry', async t => {
  const started = Promise.withResolvers(), finish = Promise.withResolvers();
  const { open } = await fixture(t, async (res, _, n) => {
    if (n === 2) { started.resolve(); await finish.promise; }
    answer(res, selected({ summary: '桌面观察', quote: n === 1 ? '伪造' : '下雪' }));
  });
  const client = open(), other = open();
  const input = { op: 'desktop', session: 'a', sourceId, text: '桌面下雪' };
  await assert.rejects(client.call(input), /invalid_memory_evidence/);
  const failed = assert.rejects(client.call(input), /session_conflict/);
  await started.promise;
  await other.call({ op: 'clear', session: 'a', revision: 0 });
  finish.resolve();
  await failed;
  assert.equal((await client.snapshot()).revision, 0);
  assert.deepEqual((await history(client)).turns, []);
  await client.call(input);
  const saved = (await memory(other, 'recall', { query: '桌面观察' })).memories[0];
  assert.equal(saved.source.evidence, 'observation');
  assert.equal(saved.source.role, 'desktop');
});

test('historical validity is local to the host and respects unresolved conflicts and expiry', async t => {
  const { open } = await fixture(t, res => answer(res,'ok'));
  const client = open();
  const at = year => year + '-02-01T00:00:00+08:00';
  const event = (id, extra) => document('workspace/ueca/events/' + id + '.json',
    { id, summary: id, recordedAt: at(2021), ...extra });
  await client.call({ op: 'write', revision: 0, documents: [
    event('early', { invalidAt: at(2024) }), event('later', { validAt: at(2022), conflictsWith: 'early', invalidAt: at(2023) }),
  ] });
  const active = async year => (await memory(client, 'as_of', { id: 'early', at: at(year) })).active;
  assert.deepEqual(await Promise.all([2020,2021,2022,2023,2024].map(active)), [false,true,false,true,false]);
  await assert.rejects(memory(client, 'lookup', { request: { op: 'as_of', id: 'early', at: at(2021) } }), /invalid_command/);
});

test('profile glossary survives restart, preserves imported rows and rejects duplicate or multiline entries', async t => {
  const key = 'workspace/partner/game-glossary.md';
  const original = '# 词典\n原词|原义';
  const calls = [
    {action:'search',query:'原词'},
    {action:'append',term:'新词',meaning:'新的解释',source:'示例帖'},
    {action:'append',term:'新词',meaning:'重复写入'},
    {action:'append',term:'其他',meaning:'换行\n伪造|条目'},
    {action:'search',query:'新词'},
  ];
  const {open,requests} = await fixture(t, (res,body,n) => {
    if (n===2 || n===4) return answer(res,'已查询');
    const args = n===1 ? calls.slice(0,4) : calls.slice(4);
    res.setHeader('Content-Type','application/json');
    res.end(JSON.stringify({choices:[{finish_reason:'tool_calls',message:{role:'assistant',content:null,
      tool_calls:args.map((a,i)=>({id:'lookup'+i,type:'function',function:{name:'game_glossary',arguments:JSON.stringify(a)}}))}}]}));
  });
  function start() {
    const previous = process.env.AKA_AGENT_TOOLS;
    process.env.AKA_AGENT_TOOLS='1';
    try { return open(); } finally {
      if (previous===undefined) delete process.env.AKA_AGENT_TOOLS;
      else process.env.AKA_AGENT_TOOLS=previous;
    }
  }
  const results = i => requests[i].body.messages.filter(m=>m.role==='tool').map(m=>JSON.parse(m.content));
  const first=start();
  await first.call({op:'write',revision:0,documents:[{key,text:original}]});
  await first.call(chat('补充词典'));
  assert.ok(requests[0].body.tools.some(t=>t.function.name==='game_glossary'));
  const [old,added,duplicate,bad]=results(1);
  assert.equal(old.matches[0].text,'原词|原义');
  assert.equal(added.added,true);
  assert.equal(duplicate.added,false);
  assert.equal(bad.error,'invalid_glossary_field');
  await first.close();
  const second=start();
  await second.call(chat('再查词典'));
  const text=(await second.snapshot()).documents.find(d=>d.key===key).text;
  assert.ok(text.startsWith(original+'\n'));
  assert.deepEqual(results(3)[0].matches,[{line:added.line,text:'新词|新的解释（示例帖）'}]);
  assert.doesNotMatch(text,/伪造|重复写入/);
});

test('desktop specialist schemas load on demand without granting external permissions', async t => {
  const {open, requests} = await fixture(t,(res,body,n)=>{
    if(n>1) return answer(res,'ok');
    res.setHeader('content-type','application/json');
    res.end(JSON.stringify({choices:[{finish_reason:'tool_calls',message:{role:'assistant',content:null,
      tool_calls:[{id:'load',type:'function',function:{name:'load_specialists',arguments:'{}'}}]}}]}));
  });
  const old=process.env.AKA_AGENT_TOOLS;
  let client;
  try { process.env.AKA_AGENT_TOOLS='1';client=open(); }
  finally { if(old===undefined)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old; }
  const result=await client.call(chat('Review a project','desktop'));
  assert.equal(result.reply,'ok');
  const names=requests.map(r=>r.body.tools.map(s=>s.function.name));
  assert.ok(names[0].includes('load_specialists')&&!names[0].includes('project_update'));
  assert.ok(names[1].includes('project_update')&&!names[1].includes('load_specialists'));
  assert.ok(names.every(list=>!list.includes('run_terminal_command')));
});

test('weak overlaps stay out of long requests while explicit recall remains available',async t=>{
  const {open,requests}=await fixture(t,res=>answer(res,'ok'));
  const c=open();
  await memory(c,'remember',{text:'绘画班的代号是紫藤'});
  await c.call(chat('按分数从高到低排列这三个小组，只写代号。'));
  assert.ok(!requests[0].body.messages[0].content.includes('紫藤'));
  assert.ok((await memory(c,'recall',{query:'代号'})).memories.some(m=>m.summary.includes('紫藤')));
  await c.call(chat('绘画班的代号是什么？'));
  assert.ok(requests[1].body.messages[0].content.includes('紫藤'));
});

test('a rejected format permits one text-only correction under the original constraint',async t=>{
  const {open,requests}=await fixture(t,(res,body,n)=>{
    if(n===2)return answer(res,'收到');
    res.setHeader('content-type','application/json');
    const args={text:'收到。谢谢。',format:'sentence',maxChars:4};
    res.end(JSON.stringify({choices:[{finish_reason:'tool_calls',message:{role:'assistant',content:null,
      tool_calls:[{id:'verify',type:'function',function:{name:'checked_reply',arguments:JSON.stringify(args)}}]}}]}));
  });
  const old=process.env.AKA_AGENT_TOOLS;
  let client;
  try { process.env.AKA_AGENT_TOOLS='1';client=open(); }
  finally { if(old===undefined)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old; }
  assert.equal((await client.call(chat('用一句话确认，四字以内','desktop'))).reply,'收到');
  assert.deepEqual(requests[1].body.tools.map(t=>t.function.name),['checked_reply']);
  assert.equal(JSON.parse(requests[1].body.messages.at(-1).content).error,'character_limit_exceeded');
});

test('desktop tools see telemetry as ephemeral context, not part of the request',async t=>{
  const {open,requests}=await fixture(t,res=>answer(res,'ok'));
  const old=process.env.AKA_AGENT_TOOLS;
  let client;
  try { process.env.AKA_AGENT_TOOLS='1';client=open(); }
  finally { if(old===undefined)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old; }
  await client.call({op:'interject',session:'desktop',text:'[空间与体感感知: 2D位置: 任务栏]\n早安'});
  assert.equal(requests[0].body.messages.at(-1).content,'早安');
  assert.match(savedContext(requests[0]).desktopTelemetry,/任务栏/);
  await client.call(chat('继续','desktop'));
  assert.ok(!JSON.stringify(requests[1].body.messages).includes('任务栏'));
});
