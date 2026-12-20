import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {once} from 'node:events';
import {mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {openCore} from '../hosts/electron.cjs';
const target=resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname,'..','target'));
const exe=process.env.AKA_TEST_CORE_EXE || join(target,'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
async function setup(t) {
  const parent=join(import.meta.dirname,'../../scratch');
  mkdirSync(parent,{recursive:true});
  const dir=mkdtempSync(join(parent,'recovery-check-')), requests=[], clients=[];
  const server=createServer(async(req,res)=>{
    let text='';for await(const b of req) text+=b;
    requests.push(JSON.parse(text));
    if(text.includes('hold-for-crash') && requests.length===1){server.emit('received');return;}
    res.setHeader('Content-Type','application/json');
    res.end(JSON.stringify({choices:[{finish_reason:'stop',message:{role:'assistant',content:'done'}}]}));
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const model={url:'http://127.0.0.1:'+server.address().port+'/v1/chat/completions',name:'test'};
  t.after(async()=>{server.closeAllConnections();server.close();await Promise.all(clients.map(c=>c.close()));rmSync(dir,{recursive:true,force:true,maxRetries:3});});
  return {dir,requests,server,model,open(){const client=openCore(exe,dir,model);clients.push(client);return client;}};
}
for(const action of ['resume','dismiss','clear'])test('abrupt exit and '+action+' are isolated from live and unrelated sessions',{timeout:15000},async t=>{
  const {dir,server,requests,model,open}=await setup(t);
  const session='desktop',query={op:'unfinished',session}, child=spawn(exe,['--data-dir',dir],{windowsHide:true,
    env:{...process.env,AKA_MODEL_URL:model.url,AKA_MODEL:model.name,AKA_API_KEY:'',AKA_AGENT_TOOLS:'1'}});
  t.after(()=>{if(child.exitCode===null)child.kill()});
  const ready=once(server,'received');
  child.stdin.write(JSON.stringify({v:1,id:1,command:{op:'interject',session,text:'hold-for-crash'}})+'\n');
  await ready;
  const c=open();
  assert.deepEqual(await c.call(query),[]);
  const stopped=once(child,'exit');child.kill();await stopped;
  const rows=await c.call(query);
  assert.equal(rows.length,1);assert.equal(rows[0].text,'hold-for-crash');
  assert.deepEqual(await c.call({...query,session:'other'}),[]);
  assert.equal(requests.length,1);
  const resume={op:'interject',session,text:'continue',resumeId:rows[0].id};
  if(action==='resume'){
    await c.call(resume);
    assert.match(JSON.stringify(requests[1]),/hold-for-crash/);
    assert.equal(requests[1].tools,undefined);
  }else if(action==='dismiss'){
    await c.call({...query,dismiss:rows[0].id});
    assert.equal((await c.call({op:'transcript',session,filter:{}})).messages.length,1);
  }else{
    const h=await c.call({op:'history',session});
    await c.call({op:'clear',session,revision:h.revision});
    assert.equal((await c.call({op:'transcript',session,filter:{}})).messages.length,0);
  }
  assert.deepEqual(await c.call(query),[]);
  await assert.rejects(c.call(resume),/stale_request/);
});
test('catalog uses the selected profile, resolves aliases and only opens a diary on explicit selection',async t=>{
  const {open,requests}=await setup(t);
  const c=open(),key='workspace/partner/game-glossary.md';
  const diary={id:'d1',date:'2026-01-02',text:'private-fixture',createdAt:'2026-01-02T00:00:00Z'};
  await c.call({op:'write',revision:0,documents:[{key,text:'sample term'},{key:'workspace/ueca/frontier.json',
    text:JSON.stringify({version:1,nextSeq:2,selfModel:{diary:[diary]}})}]});
  for(const query of ['游戏术语','那本词典','上次记的梗','sample term']){
    const {items}=await c.call({op:'workspace',query});
    assert.equal(items[0].id,key);
  }
  const result=await c.call({op:'workspace',query:diary.date});
  assert.equal(result.items.length,1);
  assert(!JSON.stringify(result).includes(diary.text));
  assert.equal((await c.call({op:'workspace',item:result.items[0].id})).items[0].text,diary.text);
  assert.equal((await c.call({op:'workspace',item:'../other'})).total,0);
  await c.call({op:'chat',session:'desktop',text:'hello'});
  assert(!JSON.stringify(requests).includes(diary.text));
  const other=await setup(t);
  assert.equal((await other.open().call({op:'workspace',query:'那本词典'})).total,0);
});
