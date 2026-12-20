import assert from 'node:assert/strict';
import {test} from 'node:test';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

test('consented article snapshots, relationship choices and reviewed shares persist per profile',async t=>{
  const base=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir=mkdtempSync(join(base,'reading-'));
  const exe=process.env.AKA_TEST_CORE_EXE||join(process.env.CARGO_TARGET_DIR||resolve(import.meta.dirname,'../target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
  let mode='read',step=0,seen,reviewed=0,bridged=0;
  const server=createServer(async(req,res)=>{
    let raw='';for await(const b of req)raw+=b;
    const body=JSON.parse(raw);
    res.setHeader('content-type','application/json');
    if(req.url==='/bridge'){
      assert.equal(body.tool,'browser_snapshot');bridged++;
      return res.end(JSON.stringify({ok:true,title:'Snowy peaks',article:'The mountain railway reopens on Friday.',url:'https://example.org/posts/72?utm_campaign=sample#bottom',text:'sample'}));
    }
    const first=body.messages[0].content;
    const finish=(content,tools)=>res.end(JSON.stringify({choices:[{message:{role:'assistant',content,tool_calls:tools},finish_reason:tools?'tool_calls':'stop'}]}));
    if(first.startsWith('Review a proposed spontaneous message')){
      const payload=JSON.parse(body.messages[1].content);
      reviewed++;
      return finish(JSON.stringify({verdict:'supported',sourceKey:payload.source.key}));
    }
    seen=JSON.parse(first.split('<memory_context>\n')[1].split('\n</memory_context>')[0]);
    const tool=(name,args)=>finish(null,[{id:'test'+step,type:'function',function:{name,arguments:JSON.stringify(args)}}]);
    if(mode==='read'){
      step++;
      if(step===1)return tool('tools_mount',{groups:['browser']});
      if(step===2)return tool('browser_snapshot',{});
      return finish('Read.');
    }
    if(mode==='reflect'){
      const post=seen.shareSources.find(p=>p.kind==='post');
      return finish(JSON.stringify(post?{action:'share',text:'The railway reopens on Friday.',evidence:post.key,quote:'railway reopens on Friday'}:{action:'silent'}));
    }
    return finish('OK');
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const url='http://127.0.0.1:'+server.address().port;
  const start=()=>{
    const vars={AKA_TOOL_BRIDGE_URL:url+'/bridge',AKA_TOOL_BRIDGE_TOKEN:'fixture',AKA_ALLOW_BROWSER:'1'};
    const old={...process.env};
    Object.assign(process.env,vars);
    try{return openCore(exe,dir,{url:url+'/v1/chat/completions',name:'test'})}
    finally{for(const k in vars)if(old[k]===undefined)delete process.env[k];else process.env[k]=old[k]}
  };
  let core=start();
  t.after(async()=>{server.closeAllConnections();server.close();await core.close();rmSync(dir,{recursive:true,force:true,maxRetries:3})});
  const run=(op,data={})=>core.call({op,session:'desktop',...data});
  const daily=action=>run('daily',{action});
  await run('autonomy',{seconds:3600,quietFrom:'00:00',quietUntil:'00:00',sharing:true});
  await daily({op:'sources',capture:true,hosts:'example.org',interests:'railway'});
  await daily({op:'add',kind:'nickname',label:'friend',scene:'greetings'});
  await run('chat',{text:'Read an article'});
  assert.equal(seen.sharedPreferences[0].label,'friend');
  assert.equal(bridged,1);
  const p=(await daily({op:'get'})).preferences;
  assert.equal(p.posts[0].url,'https://example.org/posts/72');
  await daily({op:'add',kind:'nickname',label:'reader',scene:'greetings'});
  await core.close();core=start();
  mode='reflect';
  await run('autonomy',{sharing:false});
  assert.equal((await run('think')).action,'silent');
  assert(!seen.shareSources.some(x=>x.kind==='post'));
  await run('autonomy',{sharing:true});
  const reply=await run('think');
  assert.equal(reply.action,'say');
  assert.match(reply.reply,/https:\/\/example.org\/posts\/72/);
  assert.equal(seen.sharedPreferences.length,1);
  assert.equal(seen.sharedPreferences[0].label,'reader');
  assert.equal((await run('think')).action,'silent');
  assert.equal(reviewed,1);
  const current=(await daily({op:'get'})).preferences;
  await daily({op:'stop',id:current.relations[0].id});
  await daily({op:'dislike',id:current.posts[0].id});
  mode='chat';await run('chat',{text:'Hello'});
  assert(!seen.sharedPreferences);
  assert.equal((await daily({op:'get'})).preferences.posts.length,0);
  await run('clear',{revision:(await run('history')).revision});
  assert.equal((await daily({op:'get'})).preferences.muted[0],'railway');
});
