import assert from 'node:assert/strict';
import {test} from 'node:test';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {renameSync,writeFileSync,mkdirSync,mkdtempSync,rmSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

test('learning survives model changes, respects removal, chat priority and profile controls',async t=>{
  const root=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(root,{recursive:true});
  const dir=mkdtempSync(join(root,'coach-'));
  const exe=process.env.AKA_TEST_CORE_EXE||join(process.env.CARGO_TARGET_DIR||resolve(import.meta.dirname,'../target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
  let context,learning=true;
  const server=createServer(async(req,res)=>{
    let raw='';for await(const data of req)raw+=data;
    const body=JSON.parse(raw);
    const system=body.messages[0].content;
    context=JSON.parse(system.split('<memory_context>\n')[1].split('\n</memory_context>')[0]);
    const call=learning && body.messages.at(-1).role==='user';
    const args={action:'explicit',kind:'style',topic:'length',value:'brief',quote:'short answers'};
    const message=call?{role:'assistant',content:null,tool_calls:[{type:'function',id:'style',function:{name:'companion_learn',arguments:JSON.stringify(args)}}]}:{role:'assistant',content:'OK'};
    res.setHeader('content-type','application/json');res.end(JSON.stringify({choices:[{message,finish_reason:call?'tool_calls':'stop'}]}));
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const start=name=>{
    const old=process.env.AKA_AGENT_TOOLS;
    process.env.AKA_AGENT_TOOLS='1';
    try{return openCore(exe,dir,{url:'http://127.0.0.1:'+server.address().port+'/chat/completions',name})}
    finally{if(old===undefined)delete process.env.AKA_AGENT_TOOLS;else process.env.AKA_AGENT_TOOLS=old}
  };
  let c=start('alpha');
  t.after(async()=>{await c.close();server.closeAllConnections();server.close();rmSync(dir,{recursive:true,force:true,maxRetries:2})});
  const run=(op,data={})=>c.call({op,session:'desktop',...data});
  const coach=(op='get',data={})=>run('daily',{action:{companion:true,op,...data}});
  const ask=text=>run('chat',{text});
  const {config}=await coach();
  assert.equal(config.subscribe,false);
  await assert.rejects(coach('save',{config:{...config,subscribe:true,urls:['https://example.org/']}}),/check_sources/);
  await coach('save',{config:{...config,calls:0}});
  await ask('Please give short answers');
  const row=(await coach()).rows[0];
  assert.equal(row.active,true);assert.equal(row.quote,'short answers');
  await c.close();c=start('beta');learning=false;
  await ask('What about now?');assert.equal(context.companionship[0].value,'brief');
  const snap=await c.call({op:'snapshot'});
  const preview=await c.call({op:'preview_snapshot',name:snap.name});
  assert(preview.full && preview.messages>=2 && preview.growth===1);
  await coach('edit' ,{key:row.key,value:'use detail'});
  await ask('Continue');assert.equal(context.companionship[0].value,'use detail');
  const restored=async name=>{
    const dest=await c.call({op:'restore_snapshot',name});
    const copy=openCore(exe,dest.directory);
    try{
      const state=await copy.call({op:'daily',session:'desktop',action:{op:'get',companion:true}});
      return state.rows;
    }finally{await copy.close()}
  };
  assert.equal((await restored(snap.name))[0].value,'use detail');
  await coach('remove' ,{key:row.key});learning=true;
  assert.deepEqual(await restored(snap.name),[]);
  await ask('short answers');assert.deepEqual((await coach()).rows,[]);
  await coach('resumeLearning');await ask('short answers');assert.equal((await coach()).rows.length,1);
  const rev=(await run('history')).revision;
  await assert.rejects(run('clear',{revision:rev-1,backup:true}),/session_conflict/);
  const cleared=await run('clear',{revision:rev,backup:true});
  assert.equal((await restored(cleared.backup))[0].value,'brief');
  const pair=join(dir,'memory-snapshots',cleared.backup.replace(/\.sqlite3$/,'.dialogue'));
  renameSync(pair,pair+'.temp');
  await assert.rejects(c.call({op:'preview_snapshot',name:cleared.backup}),/snapshot_untrusted/);
  renameSync(pair+'.temp',pair);
  writeFileSync(pair,'bad');
  await assert.rejects(restored(cleared.backup),/snapshot_untrusted/);
  assert.deepEqual((await coach()).rows,[]);
  await coach('save',{config:{...config,learning:false}});await ask('short answers');
  assert.deepEqual((await coach()).rows,[]);
});
