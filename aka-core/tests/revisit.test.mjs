import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {mkdirSync,mkdtempSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {DatabaseSync} from 'node:sqlite';
import {openCore} from '../hosts/electron.cjs';

const exe=process.env.AKA_TEST_CORE_EXE || resolve(process.env.CARGO_TARGET_DIR ||
  join(import.meta.dirname,'..','target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');

test('self-chosen questions survive unrelated chat, restart and failure; only real evidence can be shared',
  {timeout:100000},async t=>{
  const scratch=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(scratch,{recursive:true});
  const root=mkdtempSync(join(scratch,'aka-revisit-'));
  const pending=[], observations=[];
  const server=createServer(async (req,res)=>{
    const chunks=[]; for await(const c of req) chunks.push(c);
    const raw=Buffer.concat(chunks).toString();
    const {messages,tools=[],max_tokens}=JSON.parse(raw);
    const system=messages[0].content;
    const context=system.includes('<memory_context>')?JSON.parse(system.split('<memory_context>\n')[1].split('\n</memory_context>')[0]):null;
    const check=pending.shift();
    try {
      assert.ok(check,'unexpected model call');
      if(context?.backgroundPolicy?.automatic){
        assert.ok(!system.includes('FRONTEND_ONLY'));
        const units=[...raw].reduce((n,c)=>n+(c.codePointAt(0)<128?1:c.length===1?3:8),0);
        assert.ok(Math.ceil(units/2)+max_tokens<=4950);
        assert.ok(!raw.includes('EARLY_HISTORY'));
      }else if(context)assert.ok(system.includes('FRONTEND_ONLY'));
      const result=check(context,tools.map(x=>x.function.name),messages);
      if(result===429){res.writeHead(429);res.end('{}');return}
      const message={role:'assistant',content:typeof result==='string'?result:JSON.stringify(result)};
      if(result?.tool){
        message.content=null;
        message.tool_calls=[{id:'r',type:'function',function:{name:'revisit',arguments:JSON.stringify(result.tool)}}];
      }
      res.setHeader('content-type','application/json');
      res.end(JSON.stringify({choices:[{message,finish_reason:result?.tool?'tool_calls':'stop'}],usage:{total_tokens:20}}));
    } catch(e){observations.push(e);res.writeHead(500);res.end('{}')}
  });
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok));
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>k.startsWith('AKA_')));
  for(const k in env) delete process.env[k];
  process.env.AKA_AGENT_TOOLS='1';
  process.env.AKA_CHAT_CUES='FRONTEND_ONLY'.repeat(240);
  let c;
  const open=cb=>openCore(exe,root,{name:'fixture',url:'http://127.0.0.1:'+server.address().port+'/chat/completions'},cb);
  t.after(async()=>{await c?.close();server.close();delete process.env.AKA_AGENT_TOOLS;delete process.env.AKA_CHAT_CUES;Object.assign(process.env,env);rmSync(root,{recursive:true,force:true,maxRetries:3})});
  let sequence=0;
  const call=async(op,x={})=>{
    const request=++sequence;
    try {
      return await c.call({op,...(['inbox','memory'].includes(op)?{}:{session:'desktop'}),...x});
    } catch(error) {
      throw new Error(`revisit request ${request} (${op}): ${error.message}`,{cause:error});
    }
  };
  const db=fn=>{const d=new DatabaseSync(join(root,'dialogue.sqlite3'));try{return fn(d)}finally{d.close()}};
  const saved=()=>db(d=>JSON.parse(d.prepare("SELECT body FROM companion WHERE session='desktop'").get().body).wonder);
  const verify=()=>{if(observations.length)throw observations[0];assert.equal(pending.length,0)};
  const chat=async(text,...steps)=>{pending.push(...steps);try{await call('chat',{text})}finally{verify()}};
  async function wake(due,...steps){
    await c.close();
    db(d=>{
      d.exec("UPDATE autonomy SET body=json_set(body,'$.revisit',1,'$.lastAttempt',0);UPDATE companion SET body=json_set(body,'$.lastChat',0) WHERE session='desktop'");
      if(due)d.exec("UPDATE companion SET body=json_set(body,'$.wonder.at',unixepoch()-5400,'$.wonder.due',unixepoch()-1) WHERE session='desktop'");
    });
    pending.push(...steps);
    const event=Promise.withResolvers();
    c=open(event.resolve);
    await call('daily',{action:{op:'pulse',pose:'stand',available:true,awake:true,idle:false,idleSeconds:3}});
    const v=await event.promise;
    verify();return v;
  }
  c=open();
  await call('memory',{action:'persona',text:'fixture'});
  await call('autonomy',{seconds:60,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:3});
  await chat('EARLY_HISTORY'+'早'.repeat(500),()=> '早呀');
  await chat('你好',()=> '早呀');
  assert.equal(saved(),undefined);
  const question='开关已经打开，第一次自然思考真的成功了吗？';
  const set=q=>(ctx,tools)=>{assert.ok(tools.includes('revisit'));return {tool:{question:q,afterMinutes:70}}};
  const done=(_c,_t,m)=>{assert.equal(JSON.parse(m.at(-1).content).ok,true);return '好。'};
  await chat('开关已经打开了',set(question),done);
  assert.equal(saved().due-saved().at,4200);
  await chat('今天天气真好',ctx=>{assert.equal(ctx.runtimeObservations.earlierQuestion.dueNow,false);return '嗯。'});
  assert.equal(saved().question,question);
  const first=await wake(false,ctx=>{assert.equal(ctx.runtimeObservations.earlierQuestion,undefined);return 429});
  assert.equal(first.error,'model_rate_limited');
  assert.equal(saved().question,question);
  const second=await wake(true,ctx=>{
    assert.equal(ctx.persona,'fixture');
    assert.equal(ctx.runtimeObservations.earlierQuestion.question,question);
    assert.equal(ctx.commitments.desktop.idleSeconds,3);
    const source=ctx.shareSources.find(s=>s.kind==='observation');
    assert.equal(JSON.parse(source.excerpt).outcome,'failed');
    return {action:'share',text:'我还以为已经好了，刚才那次其实没跑完。',evidence:source.key,quote:'failed'};
  },(_,__,messages)=>{
    const {source}=JSON.parse(messages[1].content);
    assert.equal(source.kind,'observation');
    return {verdict:'supported',sourceKey:source.key};
  });
  assert.ok(second.result?.deliveryId,JSON.stringify(second));
  assert.equal(saved(),undefined);
  const item=await call('inbox');
  assert.equal(item.id,second.result.deliveryId);
  await call('inbox',{ack:item.id});
  assert.equal(await call('inbox'),null);
  const personal='明天还想画那把折扇吗？';
  const waiting=await wake(false,ctx=>{assert.equal(ctx.runtimeObservations.earlierQuestion,undefined);return {action:'silent',reason:'waiting',wonder:personal,resumeAfterMinutes:120}});
  assert.equal(waiting.result.reason,'waiting');
  assert.equal(db(d=>JSON.parse(d.prepare("SELECT body FROM companion WHERE session='desktop'").get().body).log.find(e=>e.kind==='silent').detail),'waiting');
  assert.equal(saved().due-saved().at,7200);
  await wake(true,ctx=>{assert.equal(ctx.runtimeObservations.earlierQuestion.question,personal);return {action:'silent',wonder:'先试试素色呢？',resumeAfterMinutes:30}});
  assert.equal(saved().question,'先试试素色呢？');
  await wake(true,ctx=>{assert.equal(ctx.runtimeObservations.earlierQuestion.question,'先试试素色呢？');return {action:'silent'}});
  assert.equal(saved(),undefined);
  assert.equal(await call('inbox'),null);
  await chat('还没决定',set(personal),done);
  await chat('又想起另一件事',set(question),done);
  assert.equal(saved().question,personal);
  await chat('已经有答案了',set(''),done);
  assert.equal(saved().question,question);
  await chat('另一件也想好了',set(''),done);
  assert.equal(saved(),undefined);
  const {saved:entry}=await call('memory',{action:'remember',text:'合成纸样是月白色'});
  await chat('合成纸样',set('再看看那张纸的颜色'),done);
  assert.ok(saved().references.includes(entry.id));
  await call('memory',{action:'forget',id:entry.id});
  await wake(true,ctx=>{
    assert.equal(ctx.runtimeObservations.earlierQuestion,undefined);
    assert.ok(!JSON.stringify(ctx).includes('再看看那张纸的颜色'));
    return {action:'silent'};
  });
  assert.equal(saved(),undefined);
});
