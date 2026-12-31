import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { openCore } from '../hosts/electron.cjs';

const exe = process.env.AKA_TEST_CORE_EXE || resolve(process.env.CARGO_TARGET_DIR ||
  join(import.meta.dirname, '..', 'target'), 'debug', process.platform === 'win32' ? 'aka-core.exe' : 'aka-core');
const marker = 'fixture-do-not-store';
const cases = {
  invalidAfterTool: ['decision','invalid_reflection',200,'stop',2],
  invalidDecision: ['decision','invalid_reflection',200,'stop',1],
  dropped: ['transport','model_unavailable',null,null],
  rate: ['http','model_rate_limited',429,null],
  length: ['response','incomplete_model_response',200,'length'],
  shape: ['response','invalid_model_response',200,'stop'],
  unknown: ['response','incomplete_model_response',200,'other'],
  refused: ['tool','invalid_task_source',200,'tool_calls'],
  follow: ['http','model_request_rejected',400,null,2],
  blankAfterTime: null, blankFirst: null,
  blankTwice: ['response','invalid_model_response',200,'stop',2],
  silent: null, pursue: null, boundary: null, deferred: null
};

test('scheduled reflection records only bounded failure metadata', {timeout:90000}, async t => {
  const scratch = resolve(import.meta.dirname,'../../scratch');
  mkdirSync(scratch,{recursive:true});
  const root = mkdtempSync(join(scratch,'aka-failure-'));
  const calls = new Map();
  const server = createServer(async (req,res) => {
    const chunks=[];
    for await (const chunk of req) chunks.push(chunk);
    const {model:name,tools=[],messages} = JSON.parse(Buffer.concat(chunks));
    const n = (calls.get(name) || 0) + 1;
    calls.set(name,n);
    if(name==='dropped') return req.socket.destroy();
    const status = name==='rate' ? 429 : name==='follow' && n===2 ? 400 : 200;
    res.writeHead(status,{'Content-Type':'application/json'});
    if(status!==200) return res.end(JSON.stringify({error:{message:marker}}));
    const tool = name==='refused' ? 'activity_record' : name==='follow' || (['blankAfterTime','invalidAfterTool'].includes(name) && n===1) ? 'get_time' : null;
    const finish_reason = tool ? 'tool_calls' : name==='unknown' ? marker : name==='length' ? 'length' : 'stop';
    const action = name==='pursue' ? {action:'pursue',title:'light',progress:'compared shadows',next:'dusk'} : {action:'silent'};
    const message = {role:name==='shape'?'user':'assistant',content:tool?null:JSON.stringify(action)};
    if(name==='boundary')message.content=JSON.stringify({action:'say',text:marker});
    if(name==='deferred'){
      if(n===1 && !tools.some(t=>t.function.name==='curiosity_seed'))
        message.content=JSON.stringify({action:'tools',name:'curiosity_seed'});
      else if(n!==2 || tools.length!==1 || tools[0].function.name!=='curiosity_seed') message.content='invalid';
    }
    if(name==='invalidDecision' || (name==='invalidAfterTool' && n===2))message.content='unstructured';
    if(name==='blankTwice' || (name==='blankFirst' && n===1) || (name==='blankAfterTime' && n===2))
      message.content=' \n   \t  ';
    if((name==='blankAfterTime' && n===3) || (name==='blankFirst' && n===2)){
      const receipts=messages.filter(m=>m.role==='tool');
      if(tools.length || messages.at(-1).role!=='user' || receipts.length!==(name==='blankAfterTime'?1:0))
        message.content='invalid';
    }
    if(tool) message.tool_calls=[{id:'test',type:'function',function:{name:tool,arguments:JSON.stringify({id:marker})}}];
    res.end(JSON.stringify({choices:[{finish_reason,message}],usage:{total_tokens:100}}));
  });
  await new Promise(ok=>server.listen(0,'127.0.0.1',ok));
  t.after(()=>{server.close();rmSync(root,{recursive:true,force:true,maxRetries:3})});
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>k.startsWith('AKA_')));
  for(const key of Object.keys(env)) delete process.env[key];
  process.env.AKA_AGENT_TOOLS='1';
  t.after(()=>{delete process.env.AKA_AGENT_TOOLS;Object.assign(process.env,env)});
  async function runCase([name,expected]) {
    const dir=join(root,name), file=join(dir,'dialogue.sqlite3');
    const activity=Promise.withResolvers();
    const start=()=>openCore(exe,dir,{name,url:'http://127.0.0.1:'+server.address().port+'/chat/completions',apiKey:marker},activity.resolve);
    let core=start();
    async function call(command) {
      try { return await core.call(command) }
      catch (error) { throw new Error(`${name}/${command.op}: ${error.message}`, {cause:error}) }
    }
    try {
      await call({op:'memory',action:'persona',text:'fixture'});
      await call({op:'autonomy',session:'desktop',seconds:60,quietFrom:'00:00',quietUntil:'00:00',dailyBudget:1,sharing:name!=="boundary"});
    } finally { await core.close() }
    const seed=new DatabaseSync(file);
    try { seed.exec("UPDATE autonomy SET body=json_set(body,'$.revisit',1)") } finally { seed.close() }
    core=start();
    try {
      await call({op:'daily',session:'desktop',action:{op:'pulse',awake:true,available:true,pose:'stand'}});
      const timeout=AbortSignal.timeout(45000);
      await Promise.race([activity.promise,new Promise((_,reject)=>timeout.onabort=()=>reject(Error(name)))]);
      assert.equal(await call({op:'inbox'}),null);
    } finally { await core.close() }
    const db=new DatabaseSync(file,{readOnly:true});
    try {
      const {outcome}=db.prepare('SELECT outcome FROM life_choices ORDER BY seq DESC LIMIT 1').get();
      assert.equal(outcome,expected?'failed':name==='pursue'?'pursue':'silent',name);
      const {detail}=db.prepare("SELECT json_extract(e.value,'$.detail') detail FROM companion c,json_each(c.body,'$.log') e WHERE c.session='desktop' AND json_extract(e.value,'$.kind')=? LIMIT 1").get(outcome);
      assert.equal(calls.get(name),expected?.[4]??({deferred:2,blankFirst:2,blankAfterTime:3}[name]??1),name);
      assert.ok(!detail.includes(marker));
      if(name==='invalidAfterTool'){
        const receipts=db.prepare("SELECT json_extract(body,'$.operation.phase') phase FROM life_episode WHERE json_extract(body,'$.operation.tool')='get_time'").all();
        assert.deepEqual(receipts.map(r=>r.phase),['acknowledged']);
      }
      if(!expected) return assert.equal(detail,name==='boundary'?'boundary':name==='pursue'?'':'chosen');
      const [stage,error,http,finish,requests=1]=expected;
      assert.deepEqual(JSON.parse(detail),{stage,error,http,finish,requests},name);
    } finally { db.close() }
  }
  // Each case starts two Core processes in sequence and opens its own database.
  const entries=Object.entries(cases);
  const parallel=4;
  const results=[];
  for(let i=0;i<entries.length;i+=parallel) {
    results.push(...await Promise.allSettled(entries.slice(i,i+parallel).map(runCase)));
  }
  for(const result of results) if(result.status==='rejected') throw result.reason;
});
