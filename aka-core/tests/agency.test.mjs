import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createServer} from 'node:http';
import {once} from 'node:events';
import {mkdtempSync, mkdirSync, rmSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {createInbox, calmDesktop, speechReceipt} from '../../aka-pet/web/inbox.mjs';
import {openCore} from '../hosts/electron.cjs';

const exe = process.env.AKA_TEST_CORE_EXE || join(process.env.CARGO_TARGET_DIR ||
  resolve(import.meta.dirname,'../target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
const pass = {verdict:'pass'}, reconsider = {verdict:'reconsider'};
const tool = (name,args) => ({tool:name,args});
const sleep = (action,args={}) => tool('sleep_schedule',{action,...args});
const context = request => JSON.parse(request.messages[0].content.split('<memory_context>\n')[1].split('\n</memory_context>')[0]);
const review = request => JSON.parse(request.messages[1].content);

async function setup(t,documents=[]) {
  const base = resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir = mkdtempSync(join(base,'agency-test-'));
  const pending=[], requests=[];
  const server=createServer(async(req,res)=>{
    const chunks=[];
    for await(const chunk of req) chunks.push(chunk);
    const request=JSON.parse(Buffer.concat(chunks).toString());
    requests.push(request);
    const step=pending.shift();
    if(!step){res.writeHead(500);res.end('{}');return;}
    const message={role:'assistant',content:typeof step==='string'?step:JSON.stringify(step)};
    if(step.tool){
      message.content=null;
      message.tool_calls=[{type:'function',id:'fixture-'+requests.length,
        function:{name:step.tool,arguments:JSON.stringify(step.args)}}];
    }
    res.setHeader('content-type','application/json');
    res.end(JSON.stringify({choices:[{message,finish_reason:step.tool?'tool_calls':'stop'}],usage:{total_tokens:24}}));
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const model={name:'fixture',url:'http://127.0.0.1:'+server.address().port+'/chat/completions'};
  let core;
  function start(cb){
    const vars=Object.fromEntries(Object.entries(process.env).filter(([k])=>k.startsWith('AKA_')));
    for(const k in vars)delete process.env[k];
    process.env.AKA_AGENT_TOOLS='1';
    process.env.AKA_MANAGED_HOST='1';
    try {core=openCore(exe,dir,model,cb)}
    finally{
      delete process.env.AKA_AGENT_TOOLS;delete process.env.AKA_MANAGED_HOST;
      Object.assign(process.env,vars);
    }
  }
  function db(fn){
    const conn=new DatabaseSync(join(dir,'dialogue.sqlite3'));
    try{return fn(conn)}finally{conn.close()}
  }
  start();
  t.after(async()=>{
    await core.close();server.closeAllConnections();server.close();
    rmSync(dir,{recursive:true,force:true,maxRetries:4});
  });
  const call=(op,args={},opts)=>core.call({op,...(['inbox','memory','alarms'].includes(op)?{}:{session:'desktop'}),...args},opts);
  const chat=(text,...answers)=>{pending.push(...answers);return call('interject',{text})};
  const status=()=>call('daily',{action:{op:'bedtime'}});
  async function wake(...answers){
    await core.close();
    db(d=>d.exec("UPDATE autonomy SET body=json_set(body,'$.revisit',1,'$.lastAttempt',0);UPDATE companion SET body=json_set(body,'$.lastChat',0) WHERE session='desktop'"));
    pending.push(...answers);
    const event=Promise.withResolvers();start(event.resolve);
    await call('daily',{action:{op:'pulse',pose:'stand',available:true,awake:true,idle:false,idleSeconds:3}});
    return event.promise;
  }
  if(documents.length)await core.call({op:'write',revision:0,documents});
  await call('memory',{action:'persona',text:'fixture'});
  const enable=()=>call('autonomy',{seconds:60,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:3});
  return {db,call,chat,status,wake,enable,requests,pending,reopen:async()=>{await core.close();start()}};
}

test('same farewell permits independent choices, with a verified sleep outcome across restart',async t=>{
  const f=await setup(t);
  const text='准备睡觉了，晚安';
  await f.chat(text,'晚安。我还想看一会儿。',pass);
  assert.equal((await f.status()).sleeping,false);
  await f.chat(text,sleep('sleep_now',{durationMinutes:37}),'我也躺下了。',pass);
  const status=await f.status();
  assert.equal(status.bedtimeActive,true);
  assert.equal(context(f.requests.at(-2)).bedtime.sleeping,true);
  const evidence=review(f.requests.at(-1));
  assert.equal(evidence.thisTurn[0].action,'sleep_now');
  assert.equal(evidence.thisTurn[0].ok,true);
  assert.deepEqual(evidence.restTimeline.map(e=>e.event),['scheduled','entered']);
  await f.reopen();
  assert.equal((await f.status()).planId,status.planId);
  await f.chat('现在呢？',sleep('status'),'还在休息。',pass);
  assert.equal(review(f.requests.at(-1)).thisTurn[0].result.bedtimeActive,true);
  await f.chat('结束这次休息吧',sleep('wake'),'起来了。',pass);
  assert.equal((await f.status()).sleeping,false);
  await f.chat('之前呢？','我提前结束了。',pass);
  const ctx=context(f.requests.at(-2));
  assert.equal(ctx.restTimeline.at(-1).event,'endedEarly');
  assert.equal(ctx.restTimeline.at(-1).planId,status.planId);
  assert.ok(ctx.myRecentExperiences.some(x=>x.toolReceipts?.[0]?.action==='status'));
  const h=await f.call('history');
  await f.call('clear',{revision:h.revision});
  assert.equal(f.db(d=>d.prepare('SELECT COUNT(*) n FROM life_episode').get().n),0);
});

test('unsupported draft never streams or enters history, and can be withdrawn without acting',async t=>{
  const f=await setup(t);
  const deltas=[];
  f.pending.push('我已经躺下了。',reconsider,'我还想坐会儿。',pass);
  const answer=await f.call('chat',{text:'你呢？',stream:true},{onDelta:x=>deltas.push(x)});
  assert.equal(answer.reply,'我还想坐会儿。');
  assert.equal(deltas.join(''),answer.reply);
  assert.equal((await f.status()).sleeping,false);
  assert.ok(!JSON.stringify(await f.call('history')).includes('躺下了'));
  await f.chat('还有什么安排？','我已经安排好了。',reconsider,
    sleep('sleep_now',{durationMinutes:30}),'现在安排好了。',pass);
  assert.equal((await f.status()).sleeping,true);
});

test('failed action and corrections cannot replay an effect or fabricate success',async t=>{
  const f=await setup(t);
  await f.chat('试试看',sleep('sleep_now',{end:'invalid'}),'完成了。',reconsider,'没有成功。',pass);
  assert.equal(review(f.requests[2]).thisTurn[0].ok,false);
  assert.equal(f.requests[3].tools,undefined);
  assert.equal((await f.status()).sleeping,false);
  await f.chat('再看看','还没有。',pass);
  assert.equal(context(f.requests.at(-2)).myRecentExperiences.at(-1).toolReceipts[0].error,'invalid_end_time');
  await f.chat('提醒我',tool('alarm_set',{label:'private fixture',after_seconds:500}),
    '已经提醒过你了。',reconsider,'提醒已设置，还没到时间。',pass);
  assert.equal(f.requests.at(-2).tools,undefined);
  const receipt=review(f.requests.at(-1)).thisTurn[0];
  assert.ok(receipt.scheduledFor);
  assert.equal(JSON.stringify(receipt).includes('private fixture'),false);
  await assert.rejects(f.chat('继续','已完成。',reconsider,'全做完了。',reconsider),/unverified_action/);
  assert.equal(f.pending.length,0);
});

test('chat and autonomous outreach keep a corrected inside joke separate from personal taste', {timeout:65000},async t=>{
  const f=await setup(t);
  await f.enable();
  const relations=async action=>(await f.call('daily',{action})).preferences.relations;
  const scene='下午茶';
  const [old]=await relations({op:'add',kind:'joke',label:'茶水会',scene});
  const quote='我喜欢浓茶';
  const taste={action:'explicit',kind:'taste',topic:'茶香',scene,quote,value:'我更喜欢淡茶',stance:'differ'};
  await f.chat(quote,tool('companion_learn',taste),'我倒喜欢淡一点。',pass);
  const [fixed]=await relations({op:'correct',id:old.id,kind:'joke',label:'茶香会',scene});
  await f.reopen();
  await f.chat('下午茶时间到了','茶香会开场啦。',pass);
  const chat=context(f.requests.at(-2));
  assert.deepEqual(chat.sharedPreferences.map(p=>p.label),['茶香会']);
  assert.equal(chat.sharedPreferences[0].scene,scene);
  const [own]=chat.companionship;
  assert.equal(own.owner,'self');
  assert.equal(own.stance,'differ');
  assert.equal(own.value,taste.value);
  assert.equal(own.quote,quote);
  const outreach=async()=>{
    const start=f.requests.length;
    const result=await f.wake({action:'silent',reason:'nothing_new'});
    assert.equal(result.result?.action,'silent',JSON.stringify(result));
    return context(f.requests[start]);
  };
  const first=await outreach();
  assert.equal(first.backgroundPolicy.sharing,true);
  assert.deepEqual(first.sharedPreferences,chat.sharedPreferences);
  assert.deepEqual(first.companionship,[own]);
  await relations({op:'stop',id:fixed.id});
  await f.call('daily',{action:{companion:true,op:'remove',key:own.key}});
  const next=await outreach();
  assert.equal(next.backgroundPolicy.sharing,true);
  assert.equal(next.sharedPreferences,undefined);
  assert.equal(next.companionship,undefined);
});

test('autonomous context sees rest outcomes, separate speech and revisable personal lessons', {timeout:65000},async t=>{
  const f=await setup(t);
  await f.enable();
  await f.chat('先告别吧',sleep('sleep_now',{durationMinutes:20}),'我准备好了。',pass);
  await f.chat('换个安排吧',sleep('wake'),'我起来了。',pass);
  const lesson={situation:'在看完一章后',insight:'我想先留出一段安静的时间',evidence:'先前那次休息'};
  let start=f.requests.length;
  const choose={action:'tools',name:'lesson_record'};
  const silent={action:'silent',reason:'nothing_new'};
  const result=await f.wake(choose,tool('lesson_record',lesson),silent);
  assert.equal(result.result?.action,'silent',JSON.stringify(result));
  const first=context(f.requests[start]);
  assert.equal(first.bedtime.scheduled,false);
  assert.equal(first.restTimeline.at(-1).event,'endedEarly');
  assert.ok(first.routine.lastRestMode.end);
  assert.equal(first.routine.recentRestNewestFirst[0].kind,'rest');
  assert.match(JSON.stringify(f.requests[start].messages),/准备好了/);
  const saved=JSON.parse(f.requests[start+2].messages.find(m=>m.role==='tool').content);
  assert.ok(saved.ok);
  assert.equal(saved.lesson.certainty,'candidate');
  start=f.requests.length;
  const shared=await f.wake({action:'say',text:'刚想到那件事。'});
  assert.ok(shared.result?.deliveryId,JSON.stringify(shared));
  assert.equal(context(f.requests[start]).frontier.lessons.at(-1).insight,lesson.insight);
  await f.call('inbox',{ack:shared.result.deliveryId});
  await f.chat('你刚刚在说什么？','之前的事。',pass);
  const history=f.requests.at(-2).messages;
  assert.equal(history.filter(m=>m.role==='assistant').at(-1).content,'刚想到那件事。');
  assert.equal(history.filter(m=>m.role==='assistant').at(-2).content,'我起来了。');
  assert.ok(!JSON.stringify(history).includes('当时的打算尚未核实'));
  assert.ok(history.some(m=>m.name==='desktop_event'&&/\d{4}-\d{2}-\d{2}T/.test(m.content)));
  const revision=await f.wake({action:'tools',name:'lesson_revise'},
    tool('lesson_revise',{id:saved.lesson.id,certainty:'retracted',counterexample:'后来有了新的想法'}),silent);
  assert.equal(revision.result?.action,'silent',JSON.stringify(revision));
  await f.chat('后来呢','有新想法了。',pass);
  assert.ok(!context(f.requests.at(-2)).frontier.lessons.some(l=>l.id===saved.lesson.id));
  const coach=(op,data={})=>f.call('daily',{action:{companion:true,op,...data}});
  const {config}=await coach('get');
  await coach('save',{config:{...config,learning:false}});
  await f.chat('现在呢','没什么。',pass);
  const stopped=context(f.requests.at(-2));
  assert.equal(stopped.routine.recentRestNewestFirst,undefined);
  assert.equal(stopped.frontier.lessons,undefined);
  assert.ok(stopped.routine.lastRestMode.end);
  assert.doesNotMatch(JSON.stringify(f.requests.at(-2).tools),/lesson_record|lesson_revise/);
  await f.chat('再想想',tool('lesson_record',lesson),'没有新增。',pass);
  const denial=JSON.parse(f.requests.at(-2).messages.find(m=>m.role==='tool').content);
  assert.equal(denial.error,'learning_disabled');
  await coach('save',{config});
  await f.chat('还有什么？','没有。',pass);
  assert.ok(!context(f.requests.at(-2)).frontier.lessons.some(l=>l.insight===lesson.insight));
});

test('choosing immediate sleep during idle thought completes quietly without a cancelled second action', {timeout:25000},async t=>{
  const f=await setup(t);
  await f.enable();
  const event=await f.wake({action:'tools',name:'sleep_schedule'},sleep('sleep_now',{durationMinutes:25}));
  assert.equal(event.result?.reason,'rest',JSON.stringify(event));
  assert.equal((await f.status()).bedtimeActive,true);
  assert.equal(await f.call('inbox'),null);
});

test('pure conversation retains the single generation path and an unavailable review cannot publish a claim',async t=>{
  const f=await setup(t);
  const answer=await f.chat('你好',{socialReply:'你好呀。'});
  assert.equal(answer.reply,'你好呀。');
  assert.equal(f.requests.length,1);
  await assert.rejects(f.chat('那件事呢','已经查过了。',{verdict:'invalid'}),/action_review_unavailable/);
  assert.ok(!JSON.stringify(await f.call('history')).includes('已经查过了'));
  await assert.rejects(f.chat('一句话',tool('checked_reply',{format:'sentence',text:'我查过了。'}),reconsider),/unverified_action/);
});

test('a legacy active plan and older speech remain readable without inventing an earlier tool receipt',async t=>{
  const f=await setup(t);
  await f.chat('之前的安排？',sleep('sleep_now',{durationMinutes:40}),'我先休息。',pass);
  f.db(db=>db.exec(`
    UPDATE autonomy SET body=json_remove(body,'$.bedtime.id');
    UPDATE sessions SET turns=json_remove(turns,'$[0].replied_at');
    DELETE FROM life_episode;
  `));
  await f.reopen();
  const status=await f.status();
  assert.equal(status.bedtimeActive,true);
  assert.equal(status.planId,null);
  await f.chat('你还记得吗？','现在还在休息。',pass);
  const before=context(f.requests.at(-2));
  assert.deepEqual(before.restTimeline,[]);
  assert.ok(!before.myRecentExperiences?.some(x=>x.toolReceipts));
  assert.ok(f.requests.at(-2).messages.some(m=>m.role==='assistant'&&m.content==='我先休息。'));
  await f.chat('现在起身吧',sleep('wake'),'起来了。',pass);
  assert.deepEqual(context(f.requests.at(-2)).restTimeline.map(e=>e.event),['endedEarly']);
  assert.ok(context(f.requests.at(-2)).routine.lastRestMode.end);
});

test('a real minute boundary expires a plan across restart and both kinds of conversation see the outcome',
  {timeout:105000}, async t=>{
    const f=await setup(t);
    await f.enable();
    const due=Math.ceil((Date.now()+8500)/60000)*60000;
    const end=new Date(due).toTimeString().slice(0,5);
    await f.chat('你决定吧',sleep('sleep_now',{end}),'我去休息了。',pass);
    const id=(await f.status()).planId;
    assert.ok(id);
    await new Promise(resolve=>setTimeout(resolve,1300));
    await f.reopen();
    assert.equal((await f.status()).planId,id);
    await new Promise(resolve=>setTimeout(resolve,Math.max(0,due-Date.now()+1100)));
    const status=await f.status();
    assert.equal(status.sleeping,false);
    assert.equal(status.scheduled,false);
    const start=f.requests.length;
    const result=await f.wake({action:'silent',reason:'nothing_new'});
    assert.equal(result.result?.action,'silent',JSON.stringify(result));
    await f.chat('那次安排呢？','到期了。',pass);
    for(const request of [f.requests[start],f.requests.at(-2)]) {
      const ctx=context(request);
      assert.equal(ctx.bedtime.scheduled,false);
      const last=ctx.restTimeline.at(-1);
      assert.equal(last.planId,id);
      assert.equal(last.event,'expired');
      assert.equal(Date.parse(last.plannedEnd),due);
      assert.ok(ctx.routine.lastRestMode.end);
      assert.ok(ctx.routine.recentRestNewestFirst.some(row=>row.kind==='unobserved'));
    }
    assert.equal(f.db(db=>db.prepare("SELECT COUNT(*) n FROM life_episode WHERE json_extract(body,'$.rest.event')='expired'").get().n),1);
  });

const intention = async (f,text) => (await f.call('memory',{action:'plan',kind:'personal',text})).saved.id;
const findPlan = (agency,id) => agency.intentions.find(p=>p.id===id);
const linked = (agency,id) => findPlan(agency,id).actionsNewestFirst;
const actionTool = (req,name) => req.tools?.find(t=>t.function.name===name)?.function;

test('continuity keeps simultaneous choices separate and joins later host acknowledgements by ID',async t=>{
  const f=await setup(t);
  const a=await intention(f,'观察花期'), b=await intention(f,'整理读书笔记');
  const label='private-alarm-body';
  await f.chat('你打算做什么？',tool('alarm_set',{label,after_seconds:500,pursuing:a}),
    tool('project_update',{title:'阅读',motivation:'好奇',status:'active',pursuing:b}),
    '各自有了点进展。',pass);
  const first=review(f.requests.at(-1)).agency;
  const alarm=linked(first,a)[0], project=linked(first,b)[0];
  assert.equal(alarm.currentAlarmState,'pending');
  assert.equal(project.declaredStatus,'active');
  assert.ok(project.projectId);
  assert.equal(findPlan(first,b).status,'active');
  assert.ok(!JSON.stringify(first).includes(label));
  assert.deepEqual(actionTool(f.requests[0],'alarm_set').parameters.properties.pursuing.enum,[a,b]);
  assert.equal((await f.call('alarms',{ack:alarm.alarmId})).accepted,true);
  await f.reopen();
  await f.chat('最近怎么样？',tool('get_time',{}),'让我想想。',pass);
  const after=context(f.requests.at(-2)).agency;
  assert.equal(linked(after,a)[0].currentAlarmState,'hostAcknowledged');
  assert.equal(linked(after,b)[0].projectId,project.projectId);
  assert.equal(after.otherActionsNewestFirst[0].tool,'get_time');
  assert.deepEqual(review(f.requests.at(-1)).agency,after);
  assert.ok(!f.db(d=>d.prepare("SELECT body FROM life_episode").all()).some(x=>x.body.includes(label)));
});

test('continuity honors a change of mind before side effects, without treating closure as execution',async t=>{
  const f=await setup(t);
  await f.chat('以后呢？',tool('memory_plan',{text:'收集植物图鉴'}),
    tool('memory_plan_update',{id:'i1',status:'paused',note:'想换个方向'}),
    tool('alarm_set',{pursuing:'i1',label:'blocked',after_seconds:600}),'先放一放。',pass);
  const check=review(f.requests.at(-1));
  assert.equal(check.thisTurn.at(-1).executed,false);
  assert.equal(check.thisTurn.at(-1).error,'inactive_intention');
  assert.equal((await f.call('alarms')).pending.length,0);
  assert.equal(findPlan(check.agency,'i1').status,'paused');
  assert.equal(context(f.requests.at(-2)).intentions.length,0);
  await f.reopen();
  await f.chat('后来呢？',tool('memory_plan_update',{id:'i1',status:'active'}),
    tool('alarm_set',{pursuing:'i1',label:'try',after_seconds:-5}),
    tool('memory_plan_update',{id:'i1',status:'dropped'}),'这次没成，我也不想继续了。',pass);
  const last=review(f.requests.at(-1)).agency;
  assert.equal(findPlan(last,'i1').status,'dropped');
  assert.equal(linked(last,'i1').find(a=>a.tool==='alarm_set').phase,'failed');
  assert.equal((await f.call('alarms')).pending.length,0);
});

test('continuity preserves memory provenance and hides a withdrawn source across restart',async t=>{
  const f=await setup(t);
  const id=await intention(f,'了解喜欢的花');
  const text='我喜欢浅色的鸢尾花';
  await f.chat(text,tool('memory_remember',{text,quote:text,pursuing:id}),'记下了。',pass);
  const saved=review(f.requests.at(-1)).thisTurn[0];
  assert.ok(saved.memoryId);
  await f.reopen();
  await f.chat('还记得吗？','记得。',pass);
  assert.equal(linked(context(f.requests.at(-2)).agency,id)[0].memoryId,saved.memoryId);
  await f.call('memory',{action:'forget',id:saved.memoryId});
  await f.reopen();
  await f.chat('还剩下什么？','再想想。',pass);
  assert.ok(!JSON.stringify(context(f.requests.at(-2)).agency).includes(saved.memoryId));
  assert.ok(!JSON.stringify(review(f.requests.at(-1))).includes(saved.memoryId));
});

test('continuity carries self-chosen experience into autonomous learning and back into conversation',{timeout:65000},async t=>{
  const f=await setup(t);
  await f.enable();
  const id=await intention(f,'探索自己的阅读节奏');
  await f.chat('今天怎么样？',tool('get_time',{pursuing:id}),'我想慢慢观察。',pass);
  const start=f.requests.length;
  const outcome=await f.wake({action:'tools',name:'lesson_record'},
    tool('lesson_record',{pursuing:id,situation:'读完一章',insight:'我想停下来想一想',evidence:'这次的感受'}),
    {action:'silent',reason:'nothing_new'});
  assert.equal(outcome.result?.action,'silent',JSON.stringify(outcome));
  assert.equal(linked(context(f.requests[start]).agency,id)[0].tool,'get_time');
  await f.chat('后来呢？','还想再观察一阵。',pass);
  const actions=linked(context(f.requests.at(-2)).agency,id);
  assert.equal(findPlan(context(f.requests.at(-2)).agency,id).lessons[0].id,actions[0].lessonId);
  assert.equal(actions[0].origin,'reflection');
  assert.equal(actions[0].certainty,'candidate');
  assert.ok(actions[0].lessonId);
  assert.equal(actions[1].origin,'conversation');
  assert.equal(findPlan(review(f.requests.at(-1)).agency,id).status,'active');
});

test('continuity traces direct private choices and retains the project origin after short-term history is cleared',async t=>{
  const f=await setup(t);
  const think=answer=>{f.pending.push(answer);return f.call('think')};
  const plan=await think({action:'plan',text:'记录今天的天空'});
  const id=plan.saved.id;
  const p=await think({action:'pursue',title:'观察云彩',progress:'想从云的形状入手',next:'继续观察',pursuing:id});
  const memory=await think({action:'remember',text:'我对云的形状感兴趣',pursuing:id});
  await f.chat('最近对什么感兴趣？','我对云彩感兴趣。',pass);
  const first=findPlan(context(f.requests.at(-2)).agency,id);
  assert.deepEqual(first.actionsNewestFirst.map(a=>a.decision),['remember','pursue','plan']);
  assert.equal(first.actionsNewestFirst[0].memoryId,memory.saved.id);
  assert.equal(first.projects[0].id,p.projectId);
  assert.equal(first.status,'active');
  const h=await f.call('history');
  await f.call('clear',{revision:h.revision});
  await f.reopen();
  await f.chat('最近还在看云吗？','还在想这件事。',pass);
  const next=findPlan(context(f.requests.at(-2)).agency,id);
  assert.equal(next.actionsNewestFirst,undefined);
  assert.equal(next.projects[0].id,p.projectId);
  assert.equal(next.memoryRecords[0].id,memory.saved.id);
  assert.equal(next.memoryRecords[0].verification,'inferred');
  assert.equal(next.status,'active');
});

test('continuity separates a successful query, no change, cancellation and unknown authorization',async t=>{
  const f=await setup(t);
  const id=await intention(f,'准备阅读');
  await f.chat('查一下',tool('alarm_list',{pursuing:id}),tool('alarm_cancel',{id:'a99',pursuing:id}),
    tool('alarm_set',{pursuing:'i999',label:'unrelated',after_seconds:600}),'没有安排。',pass);
  const evidence=review(f.requests.at(-1));
  assert.equal(evidence.thisTurn[2].executed,false);
  assert.equal(evidence.thisTurn[1].cancelled,false);
  assert.equal(evidence.thisTurn[0].pendingCount,0);
  assert.equal(linked(evidence.agency,id).length,2);
  await f.chat('再想想',tool('alarm_set',{pursuing:id,label:'fixture',after_seconds:500}),
    tool('alarm_cancel',{pursuing:id,id:'a1'}),'我改了主意。',pass);
  const [cancel,scheduled]=linked(review(f.requests.at(-1)).agency,id);
  assert.equal(cancel.alarmId,scheduled.alarmId);
  assert.equal(cancel.cancelled,true);
  assert.equal(scheduled.currentAlarmState,null);
  assert.equal((await f.call('alarms')).pending.length,0);
});

test('pursuing a visible intention resolves the same project from reflection and chat across restart',async t=>{
  const f=await setup(t);
  const id=await intention(f,'学习折纸'), other=await intention(f,'学习调色');
  const progress={action:'pursue',id,title:'纸鹤',progress:'整理折法',next:'折第一只'};
  await f.call('daily',{action:{op:'pulse',pose:'stand',available:true,awake:true,idle:true,idleSeconds:85}});
  f.pending.push(progress);
  const chosen=await f.call('think');
  assert.equal(chosen.action,'pursue');
  assert.notEqual(chosen.projectId,id);
  await f.reopen();
  await f.chat('后来呢？',tool('project_update',{id,status:'active',progress_note:'折了一次'}),
    tool('project_update',{id:chosen.projectId,status:'done',pursuing:other}),'折了一次。',pass);
  const state=context(f.requests.at(-2)).frontier.projects;
  assert.deepEqual(state.map(p=>p.id),[chosen.projectId]);
  assert.equal(state[0].originIntention,id);
  assert.equal(state[0].progressNotes.at(-1),'折了一次');
  assert.equal(review(f.requests.at(-1)).thisTurn.at(-1).error,'conflicting_intention');
  assert.equal(linked(review(f.requests.at(-1)).agency,id)[1].decision,'pursue');
});

test('the same visible exchange links a request, execution and reply even after newer reads',async t=>{
  const f=await setup(t);
  await f.chat('稍后叫我收衣服',tool('alarm_set',{label:'private label',after_seconds:500}),'已设好。',pass);
  await f.chat('已经收好了',tool('alarm_cancel',{id:'a1'}),'撤了。',pass);
  for(let i=0;i<4;i++) await f.chat('查一下',tool('get_time',{}),tool('alarm_list',{}),'没有待办。',pass);
  await f.reopen();
  await f.chat('之前怎么样了','提前取消。',pass);
  const a=context(f.requests.at(-2)).agency;
  const [created,cancelled]=a.changesOldestFirst;
  assert.equal(created.alarmId,cancelled.alarmId);
  assert.equal(cancelled.cancelled,true);
  assert.equal(created.observedOutcome,'cancelled');
  const pair=a.messagesByInputId[created.inputId];
  assert.equal(pair.user.excerpt,'稍后叫我收衣服');
  assert.equal(pair.assistant.excerpt,'已设好。');
  assert.ok(pair.user.at<=created.at && created.at<=pair.assistant.at);
  assert.ok(!JSON.stringify(a).includes('private label'));
  assert.deepEqual(review(f.requests.at(-1)).agency,a);
});

test('a changed topic needs a visible correction target and preserves unrelated records',async t=>{
  const f=await setup(t);
  const learn=(topic,quote,action='explicit',key)=>tool('companion_learn',{kind:'memory',topic,value:quote,quote,action,key});
  await f.chat('第一册是蓝色',learn('封皮','第一册是蓝色'),'记下了。',pass);
  await f.chat('第二册是绿色',learn('另一本','第二册是绿色'),'好。',pass);
  const key=context(f.requests.at(-2)).companionship.find(r=>r.topic==='封皮').key;
  await f.chat('第一册是白色',learn('书的颜色','第一册是白色','correct'),
    learn('书的颜色','第一册是白色','correct',key),'改好了。',pass);
  const result=review(f.requests.at(-1));
  assert.deepEqual(result.thisTurn.map(a=>a.ok),[false,true]);
  await f.reopen();
  await f.chat('书是什么颜色','白色和绿色。',pass);
  const rows=context(f.requests.at(-2)).companionship;
  assert.deepEqual(rows.map(r=>r.quote).sort(),['第一册是白色','第二册是绿色'].sort());
  assert.ok(rows.every(r=>r.reportedAtUnix && r.speaker==='user' && r.value===undefined));
  assert.deepEqual(review(f.requests.at(-1)).reportedMemories,rows);
});

test('an attributed correction supersedes a recalled inference and revised lessons drop obsolete premises',async t=>{
  const f=await setup(t);
  const text='在东门等',updated='改在南门等';
  await f.chat(text,tool('memory_remember',{text,quote:text}),
    tool('lesson_record',{situation:'错误的前提',insight:'原结论',evidence:'旧解释'}),'记住了。',pass);
  const [memory,lesson]=review(f.requests.at(-1)).thisTurn;
  await f.chat(updated,tool('memory_remember',{text:updated,quote:updated,supersedes:memory.memoryId}),
    tool('lesson_revise',{id:lesson.lessonId,certainty:'narrowed',revised_insight:'现在的结论',evidence:'新依据'}),'改好了。',pass);
  assert.deepEqual(review(f.requests.at(-1)).thisTurn.map(a=>a.ok),[true,true]);
  await f.reopen();
  await f.chat('在哪等？',tool('memory_search',{query:'等'}),'南门。',pass);
  const data=context(f.requests.at(-2));
  assert.ok(!JSON.stringify(data).includes(text));
  assert.ok(data.handoffs.some(m=>m.summary===updated));
  assert.equal(data.frontier.lessons[0].insight,'现在的结论');
  assert.equal(review(f.requests.at(-1)).savedSources[0].source.quote,updated);
  const last=actionTool(f.requests.at(-3),'memory_remember').parameters.properties;
  assert.deepEqual(last.supersedes.enum,[data.handoffs[0].id]);
  const prefs=actionTool(f.requests.at(-3),'companion_learn').parameters.properties;
  assert.ok(!prefs.kind.enum.includes('memory'));
  assert.ok(!prefs.action.enum.includes('correct'));
  assert.doesNotMatch(JSON.stringify(data.frontier.lessons),/错误的前提|旧解释/);
});

test('review outages and rejected rewrites preserve verified effects without publishing the draft',async t=>{
  const f=await setup(t);
  const set=await f.chat('稍后提醒',tool('alarm_set',{label:'fixture',after_seconds:420}),'已经响了',{verdict:'invalid'});
  assert.match(set.reply,/已设置提醒 a1/);
  assert.doesNotMatch(set.reply,/已经响了/);
  await f.reopen();
  assert.equal((await f.call('alarms')).pending.length,1);
  const cancel=await f.chat('不用了',tool('alarm_cancel',{id:'a1'}),'已完成全部任务',reconsider,'全部完成',reconsider);
  assert.match(cancel.reply,/已取消提醒 a1/);
  assert.doesNotMatch(cancel.reply,/全部/);
  assert.equal(f.requests.at(-2).tools,undefined);
  const draft=f.requests.at(-2).messages.find(m=>m.name==='draft');
  assert.deepEqual(JSON.parse(draft.content),{draft:'已完成全部任务',delivered:false});
  assert.equal((await f.call('alarms')).pending.length,0);
  await f.reopen();
  const h=await f.call('history');
  assert.doesNotMatch(JSON.stringify(h),/全部完成|已经响了/);
  assert.equal(f.db(d=>d.prepare("SELECT COUNT(*) n FROM life_episode WHERE json_extract(body,'$.operation.alarmId')='a1'").get().n),2);
});

test('attempting to duplicate a pending personal activity returns the conflict to the speaker',async t=>{
  const f=await setup(t);
  const plan=tool('commitment',{op:'self',goal:'舒展一下',steps:[{kind:'pose',value:'look',durationSeconds:60},{kind:'pose',value:'stand'}]});
  await f.chat('你自己安排就好',plan,'我等会儿想活动一下。',pass);
  await f.reopen();
  const answer=await f.chat('打算做什么',plan,'刚才的安排还在。',pass);
  assert.equal(answer.reply,'刚才的安排还在。');
  assert.equal(JSON.parse(f.requests.at(-2).messages.at(-1).content).error,'personal_activity_pending');
  assert.equal(f.requests.at(-2).tools,undefined);
  assert.equal((await f.call('daily',{action:{op:'tasks'}})).tasks.length,1);
});

test('a personal activity can seed a project without changing its execution state or absorbing a user task',async t=>{
  const f=await setup(t);
  const steps=[{kind:'pose',value:'ponder',durationSeconds:60}];
  await f.chat('你自己决定',tool('commitment',{op:'self',goal:'想好第一行',steps}),'我想一想。',pass);
  const tasks=async()=> (await f.call('daily',{action:{op:'tasks'}})).tasks;
  const [activity]=await tasks();
  await f.reopen();
  await f.call('daily',{action:{op:'pulse',pose:'stand',available:true,awake:true,idle:true,idleSeconds:85}});
  const before=(await tasks())[0];
  f.pending.push({action:'pursue',id:activity.id,title:'日记',progress:'有了开头',next:'整理'});
  const result=await f.call('think');
  assert.equal(result.action,'pursue');
  assert.notEqual(result.projectId,activity.id);
  assert.deepEqual((await tasks())[0],before);
  await f.reopen();
  await f.chat('再想想',tool('project_update',{id:activity.id,status:'active',progress_note:'想好了'}),'好了。',pass);
  const projects=context(f.requests.at(-2)).frontier.projects;
  assert.deepEqual(projects.map(p=>p.id),[result.projectId]);
  assert.equal(projects[0].originActivity,activity.id);
  const text='请帮我稍等一会儿';
  await f.chat(text,tool('commitment',{op:'create',goal:'等候',quote:text,steps}));
  const user=(await tasks()).find(p=>p.id!==activity.id);
  assert.ok(user);
  await f.chat('有变化吗',tool('project_update',{id:user.id,status:'active',title:'另一件事'}),'没有。',pass);
  assert.equal(review(f.requests.at(-1)).thisTurn[0].error,'unknown_project');
  assert.equal(context(f.requests.at(-2)).frontier.projects.length,1);
});

test('a model cannot overwrite a manually saved fact or replace its own inference without user evidence',async t=>{
  const f=await setup(t);
  const manual=await f.call('memory',{action:'remember',text:'手动保留的记录'});
  const text='手记放在书柜里';
  await f.chat(text,tool('memory_remember',{text,quote:text}),'记下了。',pass);
  const inferred=review(f.requests.at(-1)).thisTurn[0].memoryId;
  const change='手记在抽屉里';
  await f.chat(change,tool('memory_remember',{text:change,quote:change,supersedes:manual.saved.id}),
    tool('memory_remember',{text:'在盒子里',supersedes:inferred}),'未改动。',pass);
  assert.deepEqual(review(f.requests.at(-1)).thisTurn.map(r=>r.ok),[false,false]);
  await f.reopen();
  const recall=await f.call('memory',{action:'recall',query:'手'});
  assert.deepEqual(new Set(recall.memories.map(m=>m.id)),new Set([inferred,manual.saved.id]));
});

test('history receipts separate an unavailable archive and current input from earlier matches',async t=>{
  const f=await setup(t);
  const answer=await f.chat('换卡的事呢',tool('history_search',{query:'换卡'}),
    tool('alarm_list',{}),'从来没有提过。',reconsider,'肯定没有。',reconsider);
  const [step]=review(f.requests.at(-1)).thisTurn;
  assert.equal(step.coverage.aka.priorMatchesOnPage,0);
  assert.equal(step.coverage.coop.available,false);
  assert.match(answer.reply,/外部档案不可用/);
  assert.doesNotMatch(answer.reply,/肯定没有/);
  await f.reopen();
  await f.chat('再查一下',tool('history_search',{query:'换卡',source:'aka'}),'有记录。',pass);
  const [later]=review(f.requests.at(-1)).thisTurn;
  assert.equal(later.coverage.aka.priorMatchesOnPage,1);
  assert.equal(later.coverage.coop,undefined);
});

test('a correction preserves the other receipt without recovering old text, withdrawal still hides it',async t=>{
  const f=await setup(t), old='北馆三层', updated='东馆二层', label='打印样张';
  await f.chat(old+'，记下，再提醒取样。',tool('memory_remember',{text:old,quote:old}),
    tool('alarm_set',{label,after_seconds:30}),'好。',pass);
  const [fact,alarm]=review(f.requests.at(-1)).thisTurn;
  await f.chat(updated,tool('memory_remember',{text:updated,quote:updated,supersedes:fact.memoryId}),'改好了。',pass);
  const replacement=review(f.requests.at(-1)).thisTurn[0];
  assert.equal(replacement.ok,true);
  await f.reopen();
  assert.equal((await f.call('alarms',{ack:alarm.alarmId})).accepted,true);
  await f.reopen();
  await f.chat('提醒呢？',tool('alarm_list',{}),'确认了。',pass);
  const data=context(f.requests.at(-2)),check=review(f.requests.at(-1));
  const change=data.agency.changesOldestFirst.find(op=>op.alarmId===alarm.alarmId);
  assert.equal(change.currentAlarmState,'hostAcknowledged');
  assert.equal(change.inputId,undefined);
  assert.ok(!JSON.stringify(data.agency).includes(label));
  assert.ok(!JSON.stringify([data,check]).includes(old));
  assert.equal(context(f.requests.at(-3)).alarmDisplayReceipts[0].label,label);
  assert.equal(data.alarmDisplayReceipts[0].label,label);
  assert.ok(data.alarmDisplayReceipts[0].hostAcknowledgedAt);
  assert.deepEqual(data.alarmDisplayReceipts,check.alarmDisplayReceipts);
  await f.call('memory',{action:'forget',id:replacement.memoryId});
  await f.reopen();
  await f.chat('有什么记录？',tool('alarm_list',{}),'查过了。',pass);
  const last=context(f.requests.at(-2));
  assert.deepEqual(last.alarmDisplayReceipts,[]);
  assert.ok(!last.agency.changesOldestFirst.some(op=>op.alarmId===alarm.alarmId));
});

test('a rejected draft preserves the queried alarm identities and their separate display states',async t=>{
  const f=await setup(t);
  await f.chat('请提醒两件事',tool('alarm_set',{label:'蓝色标签',after_seconds:20}),
    tool('alarm_set',{label:'绿色标签',after_seconds:300}),'设好了。',pass);
  const id=review(f.requests.at(-1)).thisTurn[0].alarmId;
  await f.call('alarms',{ack:id});
  const response=await f.chat('哪一个提醒还在？',tool('alarm_list',{}),'都取消了。',reconsider,'都取消了。',reconsider);
  const check=review(f.requests.at(-1));
  assert.equal(check.pendingAtLastAlarmQuery[0].label,'绿色标签');
  assert.equal(check.alarmDisplayReceipts[0].label,'蓝色标签');
  assert.match(response.reply,/查询时待触发 · 绿色标签/);
  assert.match(response.reply,/窗口已确认显示 · 蓝色标签/);
  assert.ok(!f.db(d=>d.prepare("SELECT body FROM life_episode WHERE json_type(body,'$.operation')='object'").all())
    .some(row=>row.body.includes('色标签')));
});

test('stopping reflection preserves a queued message through restart and a single confirmed display',async t=>{
  const f=await setup(t);
  await f.enable();
  const event=await f.wake({action:'say',text:'听见风铃了吗？'});
  const id=event.result.deliveryId;
  assert.ok(id);
  const policy=args=>f.call('autonomy',args);
  await policy({seconds:0,quiet:true});
  await f.reopen();
  assert.equal(await f.call('inbox'),null);
  await policy({quiet:false,sleeping:true});
  assert.equal(await f.call('inbox'),null);
  await policy({sleeping:false});
  const history=async()=> (await f.call('history')).turns;
  assert.equal((await history()).length,0);
  const frames=[],shown=[],rendering=Promise.withResolvers();
  let idle=2;
  const box=createInbox({
    available:()=>true,
    recheck:()=>calmDesktop({idleSeconds:idle},false),
    request:(_,ack,discard)=>f.call('inbox',{ack,discard}),
    show:text=>new Promise(resolve=>{
      shown.push(text);
      rendering.resolve();
      speechReceipt([{text}],resolve,cb=>frames.push(cb)).complete(0,()=>true);
    })
  });
  box.select('fixture');
  await box.poll();
  assert.deepEqual(shown,[]);
  idle=32;
  const delivery=box.poll();
  await Promise.race([rendering.promise,delivery.then(()=>assert.fail('no pending message after stopping reflection'))]);
  frames.shift()();
  assert.equal((await history()).length,0);
  frames.shift()();
  await delivery;
  await box.poll();
  assert.deepEqual(shown,[event.result.reply]);
  assert.equal((await f.call('inbox',{ack:id})).accepted,id);
  assert.deepEqual((await history()).map(x=>x.reply),shown);
  const state=await policy({});
  assert.equal(state.seconds,0);
  assert.equal(state.shares,1);
  assert.equal(f.requests.length,1);
});

test('revoking speech cancels a queued message even with reflection stopped',async t=>{
  const f=await setup(t);
  await f.enable();
  const event=await f.wake({action:'say',text:'风停了。'});
  await f.call('autonomy',{seconds:0});
  assert.equal((await f.call('inbox')).id,event.result.deliveryId);
  await f.call('autonomy',{sharing:false});
  await f.call('autonomy',{sharing:true});
  await f.reopen();
  assert.equal(await f.call('inbox'),null);
  assert.equal((await f.call('history')).turns.length,0);
});

test('a private interest and a user request read the same local note with identical evidence',async t=>{
  const search=tool('memory_search',{query:'纸样',scope:'notes'});
  async function read(personal){
    const f=await setup(t,[{key:'workspace/notes/sample.md',text:'纸样选了青碧。'}]);
    await f.enable();
    await f.call('memory',{action:'plan',kind:'personal',text:'比较纸样的颜色'});
    const pulse={op:'pulse',pose:'stand',available:true,awake:true,idle:false,idleSeconds:3};
    if(personal){
      const event=await f.wake({action:'tools',name:'memory_search'},search,{action:'silent'});
      assert.equal(event.result.action,'silent');
      assert.equal(await f.call('inbox'),null);
      assert.deepEqual((await f.call('history')).turns,[]);
    }else{
      await f.call('daily',{action:pulse});
      await f.chat('查一下纸样。',search,'青碧。',pass);
    }
    const receipts=f.requests.flatMap(r=>r.messages.filter(m=>m.role==='tool'));
    assert.equal(receipts.length,1);
    const result=JSON.parse(receipts[0].content);
    assert.equal(result.ok,true);
    assert.equal(result.results.notes[0].summary,'纸样选了青碧。');
    const rows=f.db(d=>d.prepare("SELECT json_extract(body,'$.operation') op FROM life_episode WHERE json_extract(body,'$.operation.tool')='memory_search'").all());
    assert.equal(rows.length,1);
    const op=JSON.parse(rows[0].op);
    assert.equal(op.phase,'acknowledged');
    assert.equal(op.resultCounts.notes,1);
    return result;
  }
  assert.deepEqual(await read(true),await read(false));
});
