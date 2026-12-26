import assert from 'node:assert/strict';
import {test} from 'node:test';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdirSync,mkdtempSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {openCore} from '../hosts/electron.cjs';

test('private interest, real local progress, silence and later conversation use the same profile and authority', {timeout:60000}, async t=>{
  const base=resolve(import.meta.dirname,'../../scratch');
  mkdirSync(base,{recursive:true});
  const dir=mkdtempSync(join(base,'will-'));
  const exe=process.env.AKA_TEST_CORE_EXE || resolve(process.env.CARGO_TARGET_DIR || join(import.meta.dirname,'..','target'),'debug',process.platform==='win32'?'aka-core.exe':'aka-core');
  const responses=[], requests=[];
  const server=createServer(async(req,res)=>{
    let raw='';for await(const b of req)raw+=b;
    const body=JSON.parse(raw);requests.push(body);
    let next=responses.shift();
    if(typeof next==='function')next=next(body);
    const tool=Array.isArray(next);
    res.setHeader('content-type','application/json');
    res.end(JSON.stringify({choices:[{message:{role:'assistant',content:tool?null:typeof next==='string'?next:JSON.stringify(next??{action:'silent'}),
      ...(tool?{tool_calls:next}: {})},finish_reason:tool?'tool_calls':'stop'}]}));
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const env={AKA_AGENT_TOOLS:'1',AKA_ALLOW_BROWSER:'1',AKA_ALLOW_SCREEN_VIEW:'0',AKA_ALLOW_CUA:'0',
    AKA_ALLOW_TERMINAL:'0',AKA_TOOL_BRIDGE_URL:'',AKA_VISION_URL:'',AKA_VISION_MODEL:''};
  const start=()=>{
    const old={...process.env};Object.assign(process.env,env);
    try{return openCore(exe,dir,{url:'http://127.0.0.1:'+server.address().port+'/v1/chat/completions',name:'fixture'})}
    finally{for(const key in env)if(old[key]===undefined)delete process.env[key];else process.env[key]=old[key]}
  };
  let core=start();
  t.after(async()=>{await core.close();server.closeAllConnections();server.close();rmSync(dir,{recursive:true,force:true,maxRetries:3})});
  const call=(op,x={})=>core.call(op==='frontier'?{op,...x}:{op,session:'desktop',...x});
  const tool=(id,name,args)=>({id,type:'function',function:{name,arguments:JSON.stringify(args)}});
  const names=b=>(b.tools??[]).map(t=>t.function.name);
  const last=b=>JSON.parse(b.messages.at(-1).content);
  const context=b=>JSON.parse(b.messages[0].content.split('<memory_context>\n')[1].split('\n</memory_context>')[0]);
  const config={op:'autonomy',session:'desktop',seconds:0,sharing:false};
  await core.call(config);
  await core.call({op:'memory',action:'persona',text:'fixture'});
  responses.push(b=>{
    assert(names(b).includes('self_model_update'));
    assert(names(b).includes('web_fetch'));
    assert(!names(b).some(n=>/cua_|browser_|terminal|phone/.test(n)));
    return [tool('1','self_model_update',{aesthetic_topic:'壁纸',aesthetic_statement:'我喜欢素净留白',interest_topic:'壁纸',interest_phase:'exploring',interest_note:'看看逆光的轮廓'})];
  },b=>{
    assert.equal(last(b).ok,true);
    return [tool('2','project_update',{title:'纸灯光影',status:'active',progress_note:'我更喜欢留白的构图',next_step:'比较两种色调'})];
  },b=>{
    assert.equal(last(b).ok,true);
    return [tool('3','web_fetch',{url:'https://127.0.0.1/private'}),tool('4','memory_remember',{text:'MIXED_BATCH_MUST_NOT_PERSIST'})];
  },b=>{
    assert.equal(last(b).error,'read_alone');
    assert.equal(last(b).executed,false);
    return [tool('5','web_fetch',{url:'https://127.0.0.1/private'})];
  },b=>{
    assert.equal(last(b).error,'check_sources');
    return {action:'silent'};
  });
  assert.equal((await call('think')).action,'silent');
  assert.equal((await call('history')).turns.length,0);
  assert.equal(await core.call({op:'inbox'}),null);
  const state=await call('frontier',{action:'get'});
  assert.equal(state.projects.length,1);
  assert.equal(state.projects[0].title,'纸灯光影');
  assert.match(JSON.stringify(state.selfModel.aesthetics),/我喜欢素净留白/);
  assert.doesNotMatch(JSON.stringify(await core.snapshot()),/MIXED_BATCH_MUST_NOT_PERSIST/);
  await core.close();core=start();
  const id=state.projects[0].id;
  responses.push(b=>{
    const c=context(b);
    assert.equal(c.persona,'fixture');
    assert.equal(c.frontier.projects[0].id,id);
    assert.match(JSON.stringify(c.frontier.selfModel.aesthetics),/我喜欢素净留白/);
    return '深一点也不错，不过我还是偏爱留白。';
  });
  assert.equal((await call('chat',{text:'其实我更喜欢深色的壁纸'})).reply,'深一点也不错，不过我还是偏爱留白。');
  await core.call({op:'permissions',browser:false,screen_view:false,cua:false,terminal:false});
  responses.push(b=>{
    assert(!names(b).includes('web_fetch'));
    assert.equal(context(b).frontier.projects[0].id,id);
    return [tool('6','web_fetch',{url:'https://127.0.0.1/private'})];
  },b=>{
    assert.equal(last(b).error,'private_reflection_only');
    return [tool('7','project_update',{id,status:'paused',progress_note:'暂时不想继续了'})];
  },b=>{
    assert.equal(last(b).ok,true);return {action:'silent'};
  });
  assert.equal((await call('think')).action,'silent');
  assert.equal((await call('frontier',{action:'get'})).projects[0].status,'paused');
  assert.equal((await call('history')).turns.length,1);
  const pulse=idleSeconds=>call('daily',{action:{op:'pulse',awake:true,pose:'stand',idleSeconds,
    windowSwitchAgeSeconds:25,lastContact:{summary:'tap',ageSeconds:3}}});
  await pulse(1800);
  responses.push(b=>{
    const desktop=context(b).commitments.desktop;
    assert.equal(desktop.windowSwitchAgeSeconds,25);
    assert.equal(desktop.lastContact.summary,'tap');
    return {action:'silent',wonder:'Still reading?'};
  });
  assert.equal((await call('think')).action,'silent');
  await pulse(0);
  responses.push(b=>{
    const c=context(b);
    assert.equal(c.runtimeObservations.earlierQuestion.question,'Still reading?');
    assert.equal(c.runtimeObservations.earlierQuestion.then.idleSeconds,1800);
    assert.equal(c.commitments.desktop.idleSeconds,0);
    return 'Got it.';
  },b=>{
    assert.equal(context(b).runtimeObservations.earlierQuestion,undefined);
    return 'All right.';
  });
  await call('chat',{text:'I was watching a movie.'});
  await call('chat',{text:'Back to work.'});
  assert.equal(responses.length,0);
});
