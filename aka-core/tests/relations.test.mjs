import assert from 'node:assert/strict';
import {test} from 'node:test';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdirSync,mkdtempSync,rmSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

test('nickname consent and correction survive restart without rewriting persona or reviving forgotten preferences',async t=>{
  const base=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir=mkdtempSync(join(base,'relations-'));
  const exe=process.env.AKA_TEST_CORE_EXE||join(process.env.CARGO_TARGET_DIR||resolve(import.meta.dirname,'../target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
  const requests=[];
  let suggest=true;
  const server=createServer(async(req,res)=>{
    let raw='';for await(const b of req)raw+=b;
    requests.push(JSON.parse(raw));
    const message={role:'assistant',content:'OK'};
    if(suggest){
      suggest=false;
      message.content=null;
      message.tool_calls=[{id:'proposal',type:'function',function:{name:'relationship_candidate',
        arguments:JSON.stringify({kind:'nickname',label:'茶杯',scene:'下午茶'})}}];
    }
    res.setHeader('content-type','application/json');
    res.end(JSON.stringify({choices:[{message,finish_reason:message.tool_calls?'tool_calls':'stop'}]}));
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const start=()=>{
    const old=process.env.AKA_AGENT_TOOLS;
    process.env.AKA_AGENT_TOOLS='1';
    try{return openCore(exe,dir,{url:'http://127.0.0.1:'+server.address().port+'/v1/chat/completions',name:'sample'})}
    finally{if(old===undefined)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old}
  };
  let core=start();
  t.after(async()=>{await core.close();server.closeAllConnections();server.close();rmSync(dir,{recursive:true,force:true,maxRetries:3})});
  const daily=async action=>(await core.call({op:'daily',session:'desktop',action})).preferences.relations;
  const chat=text=>core.call({op:'chat',session:'desktop',text});
  const context=()=>requests.at(-1).messages[0].content;
  await core.call({op:'memory',action:'persona',text:'initial identity'});
  await chat('下午茶时可以叫我茶杯');
  const [pending]=await daily({op:'get'});
  assert.equal(pending.active,false);
  assert.equal(pending.proof[0].quote,'下午茶时可以叫我茶杯');
  await daily({op:'accept',id:pending.id});
  await core.close();core=start();
  await chat('你好');
  assert.match(context(),/"sharedPreferences".*茶杯/);
  assert.match(context(),/initial identity/);
  const [fixed]=await daily({op:'correct',kind:'nickname',id:pending.id,label:'小茶',scene:'下午茶'});
  assert.equal(fixed.active,true);
  assert.deepEqual(fixed.proof,[]);
  await core.close();core=start();
  await chat('今天呢');
  assert.match(context(),/"sharedPreferences".*小茶/);
  assert.deepEqual(await core.call({op:'persona_history'}),[]);
  await daily({op:'stop',id:fixed.id});
  await core.close();core=start();
  suggest=true;
  await chat('下午茶时可以叫我茶杯');
  assert.deepEqual(await daily({op:'get'}),[]);
  assert.doesNotMatch(context(),/"sharedPreferences":/);
  assert.match(context(),/initial identity/);
});
