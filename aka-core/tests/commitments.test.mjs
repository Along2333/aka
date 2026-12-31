import {test} from 'node:test';
import {DatabaseSync} from 'node:sqlite';
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

async function fixture(t) {
  const base=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir=mkdtempSync(join(base,'task-'));
  const exe=process.env.AKA_TEST_CORE_EXE || join(process.env.CARGO_TARGET_DIR || resolve(import.meta.dirname,'../target'),'debug','aka-core.exe');
  const replies=[], reviews=[], contexts=[], requests=[];
  const server=createServer(async(req,res)=>{
    const chunks=[];
    for await (const chunk of req) chunks.push(chunk);
    const {messages,tools}=JSON.parse(Buffer.concat(chunks));
    requests.push(messages);
    const memory=messages[0].content.split('<memory_context>\n')[1];
    if(memory) contexts.push(JSON.parse(memory.split('\n</memory_context>')[0]));
    const review=messages[0].content.includes('Review the delegated task');
    if(review) reviews.push(JSON.parse(messages[1].content));
    const next=replies.shift();
    const plan=typeof next==='function'?await next(reviews.at(-1)):next;
    const name=plan?.name || 'commitment';
    const call=plan?.tool && tools?.some(x=>x.function.name===name);
    const message={role:'assistant',content:call?null:JSON.stringify(review || plan?.action || plan?.verdict ? plan : {commitment:plan})};
    if(call) message.tool_calls=[{id:'task',type:'function',function:{name,arguments:JSON.stringify(plan.args || plan)}}];
    if(call && plan.also) message.tool_calls.push({id:'second',type:'function',function:{name:plan.also.name,arguments:JSON.stringify(plan.also.args)}});
    if(plan?.draft)message.content=plan.draft;
    res.setHeader('Content-Type','application/json');
    res.end(JSON.stringify({choices:[{message,finish_reason:call?'tool_calls':'stop'}]}));
  });
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok));
  const start=onEvent=>openCore(exe,dir,{url:'http://127.0.0.1:'+server.address().port+'/v1/chat/completions',name:'fixture'},onEvent);
  let core=start();
  t.after(async()=>{await core.close();server.close();rmSync(dir,{recursive:true,force:true,maxRetries:2})});
  const call=(op,x={})=>core.call(op==='frontier'?{op,...x}:{op,session:'desktop',...x});
  const daily=action=>call('daily',{action});
  const tasks=(control,id)=>daily({op:'tasks',control,id});
  const pulse=(x={})=>daily({op:'pulse',available:true,awake:true,pose:'stand',...x});
  const plan=async(goal,steps,tool=false)=>{
    replies.push({op:'create',quote:goal,goal,steps,tool});
    const answer=await call('interject',{text:goal});
    assert.match(answer.reply,/已安排/);
    return (await tasks()).tasks.find(x=>x.goal===goal).id;
  };
  return {dir,requests,raw:q=>core.call(q),daily,call,plan,tasks,pulse,reviews,replies,contexts,restart:async onEvent=>{await core.close();core=start(onEvent)}};
}
test('desktop verifies state on reconnect, pauses, confirms and never duplicates delivery',async t=>{
  const {plan,tasks,pulse,restart,daily}=await fixture(t);
  const id=await plan('等我空闲再移到左边，确认后告诉我',[
    {kind:'move',value:'left',when:'idle'},{kind:'ask',value:'继续吗'},{kind:'tell',value:'到了'}],true);
  assert.equal((await pulse()).action,undefined);
  const first=(await pulse({idle:true})).action;
  assert.equal(first.value,'left');
  await pulse({ack:first.token});
  assert.equal((await tasks()).tasks[0].index,0);
  await restart();
  await pulse({startup:true,move:'left'});
  assert.equal((await tasks()).events[1].kind,'interrupted');
  await pulse();
  assert.equal((await tasks()).tasks[0].state,'asking');
  await tasks('confirm',id);
  await tasks('pause',id);
  assert.equal((await pulse()).action,undefined);
  await tasks('resume',id);
  assert.equal((await pulse()).action.kind,'tell');
  await daily({op:'offline'});
  await restart();
  assert.equal((await tasks()).events[1].kind,'offline');
  assert.equal((await pulse({startup:true})).action,undefined);
  assert.equal((await tasks()).tasks[0].state,'blocked');
  await tasks('cancel',id);
  assert.deepEqual(await pulse(),{});
});
test('a delegated search feeds a budgeted independent review and verified delivery',async t=>{
  const {call,plan,tasks,pulse,reviews,replies}=await fixture(t);
  await call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:1});
  await plan('请回顾青瓷资料再给我结论',[{kind:'history',value:'青瓷'},{kind:'think',value:'概括'},{kind:'tell',value:'$result'}]);
  replies.push({decision:'continue',result:'检索到青瓷'});
  let action;
  for(let i=0;i<56 && !action;i++){
    action=(await pulse()).action;
    if(!action) await new Promise(ok=>setTimeout(ok,250));
  }
  assert.equal(action?.value,'检索到青瓷',JSON.stringify(await tasks()));
  assert.match(reviews[0].task.result,/青瓷/);
  assert.equal(reviews[0].desktop.pose,'stand');
  await pulse({ack:action.token});
  assert.equal((await tasks()).tasks[0].state,'done');
  assert.equal((await call('autonomy')).used,1);
});
test('after restart both record paths recall the delivered answer without repeating the lookup',async t=>{
  const f=await withTools(t);
  await f.call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:1});
  const id=await f.plan('回查聊天里的溪桥，再汇报暗号',[
    {kind:'history',value:'溪桥'},{kind:'think',value:'提取暗号'},{kind:'tell',value:'$result'}],true);
  const answer='溪桥的暗号是松墨七。';
  f.replies.push({decision:'continue',result:answer});
  let action;
  await eventually(async()=>!!(action=(await f.pulse()).action));
  assert.equal(action.value,answer);
  await f.pulse({ack:action.token});
  const saved=(await f.tasks()).tasks[0];
  assert.equal(saved.state,'done');
  for(const request of [{tool:true,name:'activity_record',args:{id}},{draft:JSON.stringify({activity_record:{id}})}]){
    await f.restart();
    f.replies.push(request);
    const response=await f.call('interject',{text:'当时查到了什么？'});
    assert.ok(response.reply.includes(answer),response.reply);
    assert.deepEqual(response.taskReceipts,[]);
    assert.deepEqual((await f.tasks()).tasks,[saved]);
  }
  assert.equal(f.reviews.length,1);
});
test('reflection and returning chat use the saved user timestamp across restart',async t=>{
  const f=await withTools(t);
  f.replies.push({draft:'好。'});
  await f.call('interject',{text:'我估计要忙两个多小时。'});
  assert.equal(f.contexts.at(-1).runtimeObservations.sinceLastUserMessage,undefined);
  const db=new DatabaseSync(join(f.dir,'dialogue.sqlite3'));
  try {
    db.exec("UPDATE companion SET body=json_set(body,'$.lastChat',unixepoch()-6060) WHERE session='desktop'");
  } finally {db.close()}
  await f.restart();
  await f.pulse({idleSeconds:300});
  f.replies.push({action:'silent',reason:'rest'});
  await f.call('think');
  const reflection=f.contexts.at(-1);
  const gap=reflection.runtimeObservations.sinceLastUserMessage;
  assert.equal(reflection.backgroundPolicy.minutesSinceChat,101);
  assert.equal(gap.display,'1小时41分钟');
  assert.ok(f.requests.at(-1).at(-1).content.includes(gap.display));
  await f.restart();
  f.replies.push({draft:'欢迎回来。'});
  await f.call('interject',{text:'刚才过了多久？'});
  const after=f.contexts.at(-1).runtimeObservations.sinceLastUserMessage;
  assert.ok(after.seconds>=gap.seconds);
  assert.equal(after.display,gap.display);
});
test('conditional elapsed report survives silence and a new chat, completes once on window acknowledgement', {timeout:60000}, async t=>{
  const f=await withTools(t);
  await f.call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:4,sharing:true});
  const quote='我估计要忙两个多小时。下次你想和我说话时，顺便告诉我从现在过了多久。';
  const args={op:'create',quote,steps:[{kind:'elapsed_on_say'}]};
  f.replies.push({tool:true,args:{op:'self',goal:'报时',steps:[{kind:'wait',durationSeconds:7800},{kind:'tell',value:'稍后'}]}},
    {tool:true,args});
  const response=await f.call('interject',{text:quote});
  assert.equal(response.taskReceipts.length,1);
  const id=response.taskReceipts[0].id;
  const sql=statement=>{
    const db=new DatabaseSync(join(f.dir,'dialogue.sqlite3'));
    try { db.exec(statement) } finally {db.close()}
  };
  const wake=async decision=>{
    sql("UPDATE autonomy SET body=json_set(body,'$.lastAttempt',0,'$.revisit',1);UPDATE companion SET body=json_set(body,'$.lastChat',unixepoch()-300,'$.lastSent',0)");
    const event=Promise.withResolvers();
    f.replies.push(decision);
    await f.restart(event.resolve);
    assert.equal((await f.pulse({startup:true,idle:true})).action,undefined);
    return (await event.promise).result;
  };
  sql("UPDATE commitments SET body=json_set(body,'$.since',unixepoch()-6060)");
  assert.equal((await wake({action:'silent'})).action,'silent');
  assert.equal((await f.tasks()).tasks[0].state,'ready');
  assert.equal(await f.raw({op:'inbox'}),null);
  f.replies.push({draft:'好。'});
  await f.call('interject',{text:'我还在忙。'});
  const said=await wake({action:'say',text:'我想到一个新点子。'});
  assert.match(said.reply,/1小时41分钟/);
  assert.match(said.reply,/我想到一个新点子/);
  assert.equal((await f.tasks()).tasks[0].state,'ready');
  await f.restart();
  const pending=await f.raw({op:'inbox'});
  assert.equal(pending.id,said.deliveryId);
  await f.raw({op:'inbox',ack:pending.id});
  const saved=(await f.tasks()).tasks[0];
  assert.equal(saved.id,id);
  assert.equal(saved.state,'done');
  assert.match(saved.result,/1小时41分钟/);
  const later=await wake({action:'say',text:'纸船漂到哪里了？'});
  assert.equal(later.reply,'纸船漂到哪里了？');
  await f.raw({op:'inbox',ack:later.deliveryId});
  f.replies.push({tool:true,args});
  const again=await f.call('interject',{text:quote});
  const second=again.taskReceipts[0].id;
  const queued=await wake({action:'say',text:'$elapsed'});
  assert.ok(queued.deliveryId);
  assert.doesNotMatch(queued.reply,/\$elapsed/);
  await f.tasks('cancel',second);
  assert.equal(await f.raw({op:'inbox'}),null);
  assert.equal((await f.tasks()).tasks.find(t=>t.id===second).state,'cancelled');
});
test('conditional elapsed reports require a user source and accept no fixed delays or sibling actions',async t=>{
  const f=await withTools(t);
  const quote='你想和我聊天时再告诉我过了多久。';
  const step={kind:'elapsed_on_say'};
  for(const args of [{op:'self',goal:quote,steps:[step]},
    {quote:'不是原话',steps:[step]}, {quote,steps:[{...step,durationSeconds:120}]},
    {quote,steps:[step,{kind:'tell',value:'强制开口'}]}]){
    f.replies.push({draft:JSON.stringify({commitment:args})});
    assert.deepEqual((await f.call('interject',{text:quote})).taskReceipts,[]);
  }
  assert.equal((await f.tasks()).tasks.length,0);
});
test('missing evidence prompts an autonomous replan and stops for confirmation',async t=>{
  const {call,plan,tasks,pulse,reviews,replies}=await fixture(t);
  await call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:1});
  await plan('核对资料',[{kind:'lookup',value:'absent-9827'},{kind:'think',value:'比较'}]);
  replies.push({decision:'replace',result:'缺少原文',steps:[{kind:'ask',value:'请提供原文'}]});
  let task;
  for(let i=0;i<56;i++){
    await pulse();
    task=(await tasks()).tasks[0];
    if(task.state==='asking') break;
    await new Promise(ok=>setTimeout(ok,250));
  }
  assert.equal(task.state,'asking',JSON.stringify(task));
  assert.equal(reviews[0].task.recovery,true);
  assert.equal(task.reason,'请提供原文');
  assert.equal(task.replans,1);
});
test('the model can repair invalid timing before a single receipt is committed',async t=>{
  const previous=process.env.AKA_AGENT_TOOLS;
  process.env.AKA_AGENT_TOOLS='1';
  let f;
  try { f=await fixture(t) }
  finally { if(previous===undefined) delete process.env.AKA_AGENT_TOOLS; else process.env.AKA_AGENT_TOOLS=previous }
  const goal='先保持一分钟再站立';
  for(const timing of [{until:'one minute'},{durationSeconds:60}]) {
    f.replies.push({tool:true,op:'create',goal,quote:goal,steps:[{kind:'pose',value:'look',...timing},{kind:'pose',value:'stand'}]});
  }
  assert.match((await f.call('interject',{text:goal})).reply,/已安排/);
  const {tasks}=await f.tasks();
  assert.equal(tasks.length,1);
  assert.equal(tasks[0].steps[0].durationSeconds,60);
  assert.equal((await f.pulse()).action.value,'look');
  await f.pulse({pose:'look'});
  const saved=(await f.tasks()).tasks[0];
  assert.equal(Date.parse(saved.steps[0].until)/1000-saved.last_seen,60);
});

test('private decisions persist, repair drift and expose only observed progress on the next turn',async t=>{
  const {pulse,replies,call,tasks,contexts,restart}=await fixture(t);
  await pulse();
  replies.push({action:'plan',text:'整理思绪',steps:[{kind:'pose',value:'ponder',durationSeconds:60}]});
  const decision=await call('think');
  assert.equal(decision.action,'plan');
  assert.equal((await call('history')).turns.length,0);
  const start=await pulse();
  assert.equal(start.action.value,'ponder');
  assert.equal(start.hold.autonomous,true);
  await pulse({pose:'ponder'});
  const first=(await tasks()).tasks[0];
  assert.equal(first.steps[1].value,'stand');
  assert.equal(first.quote,'');
  assert.equal((await pulse()).action.value,'ponder');
  await pulse({pose:'ponder'});
  const beforeRestart=(await tasks()).tasks[0];
  assert.ok(beforeRestart.log.some(event=>event.status==='lost'));
  await restart();
  assert.equal((await pulse({startup:true})).action.value,'ponder');
  await pulse({pose:'ponder'});
  replies.push({action:'silent'});
  await call('think');
  const plan=contexts.at(-1).commitments.tasks[0];
  assert.equal(plan.origin,'self');
  assert.equal(plan.remaining[0].until,first.steps[0].until);
  assert.deepEqual(plan.timeline.map(e=>e.status),['observed','lost','observed','interrupted','observed']);
  await tasks('cancel',first.id);
  assert.equal((await pulse({holding:first.id})).release,first.id);
  assert.equal((await pulse()).action,undefined);
});
test('a conversation can schedule a personal activity without attributing it to the user',async t=>{
  const {pulse,replies,call,tasks}=await fixture(t);
  replies.push({op:'self',goal:'休息片刻',steps:[{kind:'pose',value:'look',durationSeconds:90}]});
  const r=await call('interject',{text:'今天过得怎样？'});
  assert.match(r.reply,/休息片刻/);
  const p=(await tasks()).tasks[0];
  assert.equal(p.autonomous,true);
  assert.equal(p.quote,'');
  assert.equal((await pulse()).action.value,'look');
  const reserved=await pulse({holding:p.id,reserved:true});
  assert.equal(reserved.release,p.id);
  assert.equal(reserved.action,undefined);
  assert.equal((await tasks()).tasks[0].state,'cancelled');
});

async function eventually(check) {
  for(let i=0;i<120;i++){
    if(await check()) return;
    await new Promise(ok=>setTimeout(ok,100));
  }
  assert.fail('timed out waiting for task progress');
}

test('a duplicate goal rolls back the whole batch',async t=>{
  const {call,replies,tasks}=await withTools(t);
  const args={op:'create',goal:'整理甲',quote:'整理甲',steps:[{kind:'think',value:'分析'}]};
  replies.push({tool:true,args,also:{name:'commitment',args}});
  await assert.rejects(call('interject',{text:'整理甲'}),/invalid_or_duplicate_goal/);
  assert.equal((await tasks()).tasks.length,0);
});

test('a malformed batch can be repaired and queried as a group',async t=>{
  const {call,replies,tasks}=await withTools(t);
  const item=goal=>({goal,quote:goal,steps:[{kind:'think',value:goal},{kind:'tell',value:'deliver later'}]});
  const batch=(a,b,name='commitment')=>({tool:true,name,args:a,also:{name,args:b}});
  replies.push({tool:true,args:item('整理甲'),also:{name:'memory_search',args:{query:'文档'}}},
    batch(item('整理甲'),{...item('整理乙'),steps:[]}),batch(item('整理甲'),item('整理乙')));
  await call('interject',{text:'整理甲和整理乙'});
  const list=(await tasks()).tasks;
  assert.equal(list.length,2);
  assert.ok(list.every(p=>p.steps[1].value==='$result'));
  replies.push(batch({id:list[0].id},{id:list[1].id},'activity_record'),{draft:'都还在等待。'});
  assert.equal((await call('interject',{text:'这两项进度如何？'})).reply,'都还在等待。');
  assert.equal((await tasks()).tasks.length,2);
});

test('parallel reviews survive foreground chat and reject cancelled results',async t=>{
  const {call,replies,reviews,pulse,tasks}=await withTools(t);
  await call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:6});
  const create=goal=>({op:'create',id:'model-invented',goal,quote:goal,steps:[{kind:'think',value:goal},{kind:'tell',value:'$result'}]});
  replies.push({tool:true,args:create('整理甲'),also:{name:'commitment',args:create('整理乙')}});
  await call('interject',{text:'整理甲，整理乙'});
  const list=(await tasks()).tasks;
  assert.equal(list.length,2);
  assert.ok(list.every(p=>p.id!=='model-invented'));
  assert.notEqual(list[0].id,list[1].id);
  const a=Promise.withResolvers(), b=Promise.withResolvers(), chat=Promise.withResolvers();
  const delayed=r=>r.task.goal==='整理甲'?a.promise:b.promise;
  replies.push(delayed,delayed);
  await pulse({busy:true});
  await eventually(()=>reviews.length===2);
  assert.ok((await tasks()).tasks.every(p=>p.processing));
  let started=false;
  replies.push(()=>{started=true;return chat.promise});
  const pending=call('interject',{text:'你好呀'});
  try {
    await eventually(()=>started);
    const id=list.find(p=>p.goal==='整理乙').id;
    await tasks('cancel',id);
    b.resolve({decision:'continue',result:'取消的结果'});
    a.resolve({decision:'continue',result:'甲的结果'});
    await eventually(async()=>(await tasks()).tasks.some(p=>p.result==='甲的结果'&&p.index===1));
    assert.equal((await pulse({busy:true})).action,undefined);
    const cancelled=(await tasks()).tasks.find(p=>p.id===id);
    assert.equal(cancelled.state,'cancelled');
    assert.equal(cancelled.result,'');
  } finally {
    chat.resolve({draft:'你好！'});
    a.resolve({}); b.resolve({});
  }
  assert.equal((await pending).reply,'你好！');
  assert.equal((await pulse()).action.value,'甲的结果');
  assert.equal(reviews.length,2);
});

test('three review slots release capacity for queued work without duplicate requests',async t=>{
  const {call,replies,reviews,pulse,tasks,plan}=await fixture(t);
  await call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:6});
  for(const goal of ['甲','乙','丙','丁']) await plan(goal,[{kind:'think',value:goal}]);
  const gate=Promise.withResolvers();
  replies.push(...Array.from({length:4},()=>async r=>{
    await gate.promise;
    return {decision:'continue',result:r.task.goal};
  }));
  await pulse();
  try {
    await eventually(()=>reviews.length===3);
    assert.equal((await tasks()).tasks.filter(p=>p.processing).length,3);
  } finally { gate.resolve(); }
  await eventually(async()=>(await tasks()).tasks.every(p=>p.state==='done'&&p.result===p.goal));
  assert.equal(new Set(reviews.map(r=>r.task.goal)).size,4);
  assert.equal(reviews.length,4);
});

test('alternate evidence and rejected drafts retain context until verified',async t=>{
  const {call,replies,reviews,pulse,tasks,plan}=await fixture(t);
  await call('autonomy',{seconds:600,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:6});
  await plan('核对青瓷，输出标题',[
    {kind:'history',value:'none-9730',alternatives:['青瓷']},
    {kind:'think',value:'概括',required:['标题'],format:'json'},
    {kind:'tell',value:'$result'}]);
  const final=JSON.stringify({标题:'青瓷'});
  replies.push({decision:'continue',result:'{}'},{decision:'continue',result:final});
  await pulse();
  await eventually(async()=>(await tasks()).tasks[0].index===2);
  assert.equal(reviews.length,2);
  assert.match(reviews[1].task.failure,/标题/);
  assert.match(reviews[1].task.result,/青瓷/);
  assert.equal((await pulse()).action.value,final);
});

async function withTools(t){
  const previous=process.env.AKA_AGENT_TOOLS;
  process.env.AKA_AGENT_TOOLS='1';
  t.after(()=>{if(previous===undefined) delete process.env.AKA_AGENT_TOOLS; else process.env.AKA_AGENT_TOOLS=previous});
  return fixture(t);
}
test('a private tool choice follows an intention across restarts and never repeats it',async t=>{
  const {pulse,call,replies,contexts,restart,tasks}=await withTools(t);
  await pulse();
  replies.push({action:'plan',text:'找件感兴趣的小事'});
  const note=await call('think');
  await restart();
  await pulse();
  replies.push({tool:true,name:'personal_activity',args:{goal:'换个位置',intentionId:note.saved.id,steps:[{kind:'move',value:'left'}]}});
  const p=await call('think');
  assert.equal((await pulse()).action.value,'left');
  await pulse({move:'left'});
  await restart();
  await pulse({move:'left'});
  replies.push({action:'silent'});
  await call('think');
  const link=contexts.at(-1).commitments.linkedActivities[note.saved.id];
  const agency=contexts.at(-1).agency;
  assert.deepEqual(agency.intentions.find(i=>i.id===note.saved.id).taskIds,[p.saved]);
  assert.equal(agency.tasks.find(t=>t.id===p.saved).state,'done');
  assert.equal(agency.intentions.find(i=>i.id===note.saved.id).status,'active');
  assert.equal(link.activity,p.saved);
  assert.equal(link.state,'done');
  assert.equal((await tasks()).tasks.length,1);
});
test('a writing step without a receipt cannot start after recovery or partially register a batch',async t=>{
  const {dir,call,replies,plan,pulse,tasks,restart}=await withTools(t);
  const text='先观望，再做笔记';
  const request=value=>({op:'create',goal:value,quote:text,steps:[{kind:'pose',value,durationSeconds:30}]});
  replies.push({tool:true,args:request('look'),also:{name:'commitment',args:request('jot-note')}});
  await call('interject',{text});
  assert.equal((await tasks()).tasks.length,0);
  const id=await plan('观望片刻',request('look').steps);
  const db=new DatabaseSync(join(dir,'dialogue.sqlite3'));
  try {
    db.prepare("UPDATE commitments SET body=json_set(body,'$.steps[0].value','jot-note') WHERE id=?").run(id);
  } finally {db.close()}
  await restart();
  assert.equal((await pulse()).action,undefined);
  assert.equal((await tasks()).tasks[0].state,'blocked');
});
test('a delegated writing pose needs a saved entry and a verified match to the request',async t=>{
  const {call,replies,pulse,tasks,restart,requests}=await withTools(t);
  const text='写一则雨天的手记';
  const plan={op:'create',goal:text,quote:text,steps:[{kind:'pose',value:'write-diary',durationSeconds:30}]};
  replies.push(plan);
  await call('interject',{text});
  assert.equal((await tasks()).tasks.length,0);
  assert.equal((await pulse()).action,undefined);
  const entry='雨天，水珠像一排玻璃扣子。';
  replies.push({tool:true,name:'load_specialists',args:{}},
    {tool:true,name:'self_model_update',args:{diary_text:entry}},{verdict:'grounded'},
    {tool:true,args:plan},{verdict:'fulfilled'});
  await call('interject',{text});
  const check=requests.find(m=>m[1]?.content?.includes('savedText'));
  assert.match(check[0].content,/json/i);
  assert.deepEqual(JSON.parse(check[1].content),{goal:text,savedText:entry});
  await restart();
  const [task]=(await tasks()).tasks;
  const state=await call('frontier',{action:'get'});
  assert.ok(task.diary_receipt);
  assert.equal(task.diary_receipt,state.selfModel.diary.at(-1).id);
  assert.equal((await pulse()).action.value,'write-diary');
});
test('diary review rejects unverified memories and later supplies only receipts for verified writes',async t=>{
  const {pulse,call,replies,contexts,restart}=await withTools(t);
  await pulse();
  for(const verdict of ['withhold','grounded']){
    replies.push({tool:true,name:'self_model_update',args:{diary_text:verdict==='withhold'?'昨晚见到了山谷':'此刻想念山谷'}},{verdict},{action:'silent'});
    await call('think');
  }
  await restart();
  await pulse();
  replies.push({action:'silent'});
  await call('think');
  const data=contexts.at(-1);
  assert.equal(data.frontier.selfModel.diaryReceipts.length,1);
  assert.ok(Date.parse(data.frontier.selfModel.diaryReceipts[0].savedAt)>0);
  assert.doesNotMatch(JSON.stringify(data),/山谷/);
});

test('private work retains the activity from a mixed reflection and separates interrupted observations',async t=>{
  const {pulse,call,replies,contexts,restart,tasks}=await withTools(t);
  await pulse();
  await pulse();
  const args={goal:'看看窗外',steps:[{kind:'pose',value:'look',durationSeconds:120}]};
  replies.push({tool:true,name:'personal_activity',args,also:{name:'daily_reflection',args:{}}});
  const plan=await call('think');
  assert.equal(plan.action,'plan');
  assert.equal((await pulse()).action.value,'look');
  await restart();
  await pulse({pose:'look',holding:plan.saved});
  replies.push({action:'silent'});
  await call('think');
  assert.equal((await tasks()).tasks.length,1);
  const spans=contexts.at(-1).runtimeObservations.recentSamplesNewestFirst;
  assert.deepEqual(spans.map(s=>[s.pose,s.samples]),[['look',1],['stand',3]]);
});

test('writing requires reviewed stored text even after a rejected draft',async t=>{
  const {pulse,call,replies,tasks}=await withTools(t);
  await pulse();
  const plan={tool:true,name:'personal_activity',args:{goal:'记一笔',steps:[{kind:'pose',value:'write-diary',durationSeconds:30}]}};
  const write={tool:true,name:'self_model_update',args:{diary_text:'现在想念秋天'}};
  replies.push(plan,write,{verdict:'withhold'},plan,{action:'silent'});
  await call('think');
  assert.equal((await tasks()).tasks.length,0);
  replies.push(write,{verdict:'grounded'},plan,{verdict:'missing'},{action:'silent'});
  await call('think');
  assert.equal((await tasks()).tasks.length,0);
  replies.push(write,{verdict:'grounded'},plan,{verdict:'fulfilled'});
  await call('think');
  const [activity]=(await tasks()).tasks;
  const state=await call('frontier',{action:'get'});
  assert.ok(activity.diary_receipt);
  assert.equal(activity.diary_receipt,state.selfModel.diary.at(-1).id);
});

test('project checklist survives restart and blocks an unsupported completion',async t=>{
  const {call,replies,restart,contexts}=await withTools(t);
  const steps=[{id:'a',title:'构思',status:'done',note:'已有提纲'},{id:'b',title:'修改',status:'pending',doneCriteria:'完成修改稿'}];
  replies.push({tool:true,name:'project_update',args:{title:'短文',status:'active',steps}},{action:'silent'});
  await call('think');
  await restart();
  replies.push({action:'silent'});
  await call('think');
  const [p]=contexts.at(-1).frontier.projects;
  assert.equal(p.nextStep,'修改');
  replies.push({tool:true,name:'project_update',args:{id:p.id,status:'done'}},{action:'silent'});
  await call('think');
  assert.equal((await call('frontier',{action:'get'})).projects[0].status,'active');
});

test('a promise draft can be replaced before delivery without repeating it',async t=>{
  const {call,replies}=await withTools(t);
  replies.push({draft:'我先去帮你查一下'},{tool:true,name:'get_time',args:{}},{draft:'已经核对时间了。'});
  const result=await call('interject',{text:'当地时间呢？'});
  assert.equal(result.reply,'已经核对时间了。');
});

test('unsupported pose blocks before dispatch and an unread notice survives until acknowledged',async t=>{
  const {pulse,plan,tasks,daily}=await fixture(t);
  await plan('喝茶一分钟',[{kind:'pose',value:'sip-tea',durationSeconds:60}]);
  const first=await pulse({supportedPoses:['stand','sleep']});
  assert.ok(!first.action);
  assert.equal((await tasks()).tasks[0].state,'blocked');
  const notice=await pulse();
  assert.ok(notice.noticeId);
  assert.equal((await pulse()).noticeId,notice.noticeId);
  assert.ok(!(await pulse({noticeAck:notice.noticeId})).notice);
  const timeline=await daily({op:'get',companion:true});
  assert.equal(timeline.activityLog[0].state,'blocked');
});

for (const rollback of [false,true]) test('personal plan and memory share a transaction, rollback='+rollback,async t=>{
  const f=await withTools(t);
  await f.raw({op:'memory',action:'persona',text:'fixture'});
  await f.pulse();
  const revision=(await f.raw({op:'status'})).revision;
  if(rollback){
    const db=new DatabaseSync(join(f.dir,'dialogue.sqlite3'));
    try{db.exec("CREATE TRIGGER reject_plan BEFORE INSERT ON commitments BEGIN SELECT RAISE(ABORT,'stop'); END")}finally{db.close()}
  }
  const text='我只喝花茶。你今天过得怎样？';
  f.replies.push({tool:true,args:{op:'self',goal:'休息片刻',steps:[{kind:'pose',value:'look',durationSeconds:90}]}},
    {draft:JSON.stringify({reply:'我准备休息片刻。',memory:{summary:'只喝花茶',quote:'只喝花茶'}})});
  const pending=f.call('interject',{text});
  if(rollback)await assert.rejects(pending);
  else{
    const response=await pending;
    assert(response.memory);
    assert.equal(response.taskReceipts[0].id,(await f.tasks()).tasks[0].id);
  }
  const staged=JSON.parse(f.requests[1].at(-1).content);
  assert.equal(staged.pendingCommit,true);
  assert.equal(staged.saved,false);
  await f.restart();
  assert.equal((await f.tasks()).tasks.length,rollback?0:1);
  assert.equal((await f.call('history')).turns.length,rollback?0:1);
  assert.equal((await f.raw({op:'status'})).revision,revision+(rollback?0:1));
  if(!rollback){
    assert.equal((await f.pulse({startup:true})).action.value,'look');
    f.replies.push({draft:'在这里。'});
    await f.call('interject',{text:'刚才安排了什么？'});
    assert.deepEqual(f.contexts.at(-1).commitments.lastUserTurnTaskIds,[(await f.tasks()).tasks[0].id]);
  }
});

test('plain conversation has no task receipt, an exhausted repair cannot echo a promise',async t=>{
  const f=await withTools(t);
  const wish='我想等风停了再走走。';
  f.replies.push({draft:wish});
  const answer=await f.call('interject',{text:'在想什么？'});
  assert.equal(answer.reply,wish);
  assert.deepEqual(answer.taskReceipts,[]);
  await f.restart();
  f.replies.push({draft:'我答应你，下次上线再告诉你。'});
  const unbound=await f.call('interject',{text:'下次再说吧。'});
  assert.deepEqual(unbound.taskReceipts,[]);
  const draft='我这就去整理。';
  f.replies.push({draft},{draft},{draft});
  const failed=await f.call('interject',{text:'把资料整理一下。'});
  assert.notEqual(failed.reply,draft);
  assert.deepEqual(f.contexts.at(-1).commitments.lastUserTurnTaskIds,[]);
  assert.deepEqual(failed.taskReceipts,[]);
  assert.equal((await f.tasks()).tasks.length,0);
});

test('a mixed activity record request can recover without executing its sibling',async t=>{
  const f=await withTools(t);
  const id=await f.plan('看一会儿',[{kind:'pose',value:'look'}],true);
  await f.pulse({pose:'look'});
  const record={tool:true,name:'activity_record',args:{id}};
  f.replies.push({...record,also:{name:'get_time',args:{}}},record);
  const response=await f.call('interject',{text:'刚才怎么样？'});
  const results=f.requests.at(-1).filter(m=>m.role==='tool').map(m=>JSON.parse(m.content));
  assert.deepEqual(results.map(r=>r.executed),[false,false]);
  assert.match(response.reply,/确认 look/);
});
test('a desktop observation supplies a bounded record without a fabricated learning result',async t=>{
  const f=await withTools(t);
  const id=await f.plan('读一读这份资料',[{kind:'pose',value:'browse-read'}],true);
  await f.pulse({pose:'browse-read'});
  f.replies.push({tool:true,name:'activity_record',args:{id}},{draft:'我已经全部学会了。'});
  const response=await f.call('interject',{text:'进度如何？'});
  assert.match(response.reply,/browse-read/);
  assert.match(response.reply,/尚无资料读取/);
  assert.doesNotMatch(response.reply,/全部学会/);
  assert.deepEqual(f.contexts.at(-1).commitments.tasks[0].verifiedEvidence,['desktopSample']);
});

test('mixed preference and private activity can be separated without partial effects',async t=>{
  const f=await withTools(t);
  await f.raw({op:'memory',action:'persona',text:'fixture'});
  const args={op:'self',goal:'休息片刻',steps:[{kind:'pose',value:'look',durationSeconds:90}]};
  const memory={summary:'只喝花茶',quote:'只喝花茶'};
  f.replies.push({tool:true,args,also:{name:'memory_remember',args:{text:'未确认的内容',quote:memory.quote}}},
    {tool:true,args},{draft:JSON.stringify({reply:'我准备休息片刻。',memory})});
  const response=await f.call('interject',{text:'我只喝花茶。你可以自己安排休息。'});
  assert.ok(response.memory);
  for(const receipt of f.requests[1].slice(-2))assert.equal(JSON.parse(receipt.content).executed,false);
  await f.restart();
  assert.equal((await f.tasks()).tasks.length,1);
  const recall=query=>f.raw({op:'memory',action:'recall',query});
  assert.equal((await recall('花茶')).memories.length,1);
  assert.equal((await recall('未确认的内容')).memories.length,0);
});
