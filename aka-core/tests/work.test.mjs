import assert from 'node:assert/strict';
import {test} from 'node:test';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

test('plans ride on actual reads, receipts stay ordered and private thought has no work plan',{timeout:12000},async t=>{
  const base=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir=mkdtempSync(join(base,'work-'));
  const exe=process.env.AKA_TEST_CORE_EXE||join(process.env.CARGO_TARGET_DIR||resolve(import.meta.dirname,'../target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
  const requests=[],progress=[],waiting=Promise.withResolvers();
  const tool=(id,name,args)=>({id,type:'function',function:{name,arguments:JSON.stringify(args)}});
  const server=createServer(async(req,res)=>{
    let raw='';for await(const b of req)raw+=b;
    const body=JSON.parse(raw);
    res.setHeader('content-type','application/json');
    if(req.url==='/bridge'){
      progress.push(body);
      return res.end('{"ok":true}');
    }
    const n=requests.push(body);
    if(n===6){waiting.resolve();return;}
    const tools=n===8?[tool('same','work_plan',{steps:['核对','总结'],current:1}),
      {id:'same',type:'function',function:{name:'get_time',arguments:'{broken'}}]:
      n===9?[tool('fixed','get_time',{})]:n===5?[tool('plan2','work_plan',{steps:['准备','读取'],current:1}),tool('time','get_time',{})]:n===1?[tool('p','work_plan',{steps:['查时间','核对资料'],current:1}),tool('a','get_time',{}),tool('b','tools_mount',{groups:['browser']})]:
      n===2?[tool('q','work_plan',{current:2}),tool('c','web_fetch',{url:'invalid'}),tool('d','web_fetch',{url:'invalid'}),tool('e','get_time',{})]:undefined;
    const content=tools?null:n===10?'重新核对好了。':n===7?'已停下。':n===3?'时间已核对，资料地址无效。':'{"action":"silent"}';
    res.end(JSON.stringify({choices:[{message:{role:'assistant',content,tool_calls:tools},finish_reason:tools?'tool_calls':'stop'}]}));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const url='http://127.0.0.1:'+server.address().port;
  const vars={AKA_TOOL_BRIDGE_URL:url+'/bridge',AKA_TOOL_BRIDGE_TOKEN:'fixture',AKA_ALLOW_BROWSER:'1'};
  const old={...process.env};
  Object.assign(process.env,vars);
  let core;
  try{core=openCore(exe,dir,{url:url+'/v1/chat/completions',name:'fixture'})}
  finally{for(const k in vars)if(old[k]===undefined)delete process.env[k];else process.env[k]=old[k]}
  t.after(async()=>{server.closeAllConnections();server.close();await core.close();rmSync(dir,{recursive:true,force:true,maxRetries:3})});
  const answer=await core.call({op:'interject',session:'desktop',text:'查时间，核对资料。'});
  assert.equal(answer.reply,'时间已核对，资料地址无效。');
  assert.equal(requests.length,3);
  assert.deepEqual(progress.map(x=>x.args.status),['1/2 · 查时间','2/2 · 核对资料']);
  assert.ok(requests[0].tools.some(t=>t.function.name==='work_plan'));
  const receipts=requests[2].messages.filter(x=>x.role==='tool');
  assert.deepEqual(receipts.map(r=>r.tool_call_id),['p','a','b','q','c','d','e']);
  assert.equal(JSON.parse(receipts[4].content).ok,false);
  assert.equal(JSON.parse(receipts[6].content).ok,true);
  await core.call({op:'think',session:'desktop'});
  assert.ok(!requests[3].tools?.some(t=>t.function.name==='work_plan'));
  assert.equal(progress.length,2);
  const active=core.call({op:'interject',session:'desktop',text:'开始第二次检查'});
  const interrupted=assert.rejects(active,/interrupted/);
  await waiting.promise;
  const changed=await core.call({op:'interject',session:'desktop',text:'先停一下'});
  await interrupted;
  assert.equal(changed.reply,'已停下。');
  assert.equal(requests.length,7);
  const fixed=await core.call({op:'interject',session:'desktop',text:'重新核对'});
  assert.equal(fixed.reply,'重新核对好了。');
  const repair=requests[8].messages.filter(x=>x.role==='tool').slice(-2);
  assert.notEqual(repair[0].tool_call_id,repair[1].tool_call_id);
  assert.deepEqual(repair.map(x=>JSON.parse(x.content).error),['batch_not_executed','invalid_arguments']);
  assert.equal(progress.length,3);
});
