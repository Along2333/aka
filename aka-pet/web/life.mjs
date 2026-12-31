// Keep a short-lived interaction history in this window only.
export function touchResponse(state,zone,count,focused) {
  if(focused || !['head','paw'].includes(zone) || count>4)return null;
  const v=state.valence??0, a=state.arousal??.32, energy=state.energy??.72;
  const comfort=v<-.12, intensity=(energy+.25)/(1+count*.65);
  const valence=Math.min(.86,v+intensity*(comfort?.13:.055));
  const arousal=Math.max(.1,Math.min(.85,a+intensity*(comfort||energy<.35?-.065:.035)));
  const cause=(zone==='head'?'被轻轻摸了摸头':'被碰了碰爪子')+(count>1?'，又回应了一次':'');
  return {valence,arousal,cause,moodLabel:comfort?'稍微放松':energy<.35?'困倦':'亲近'};
}
export function chooseAct(pool,last,suggestion,random=Math.random) {
  const options=pool.filter(x=>x!==last);
  if(suggestion && suggestion!==last && random()<.55)return suggestion;
  const choices=options.length?options:pool;
  return choices[Math.floor(random()*choices.length)];
}
export async function presentAlarm(profile,ready,request,show,storage) {
  if(!ready(profile))return;
  const first=(await request(profile,null))?.due?.[0];
  if(!first?.id || !ready(profile))return;
  // Persist only the display receipt. A failed Core write may leave this alarm due.
  const key='aka.alarm.v1.'+profile;
  const token=JSON.stringify([first.id,first.createdAt,first.fireAtUnix]);
  const receipts=JSON.parse(storage?.getItem(key) || '[]');
  if(!Array.isArray(receipts))throw Error('invalid_delivery_cache');
  if(!receipts.includes(token)){
    if(!await show(first.label))return;
    storage?.setItem(key,JSON.stringify([token,...receipts.slice(0,63)]));
  }
  await request(profile,first.id);
}
export function lifeRows(st,labels) {
  const facts=st.lifeToday??{};
  const spans=(facts.recentSamplesNewestFirst??[]).filter(x=>x.samples>=2 && !['unknown','busy'].includes(x.pose));
  const rows=spans.map(x=>({at:x.firstUnix,end:x.lastUnix,label:labels[x.pose]||x.pose}));
  const states={ready:'待继续',running:'执行中',review:'待复查',blocked:'受阻',asking:'等待确认',paused:'已暂停',cancelled:'已取消',done:'已完成'};
  for(const x of st.activityLog??[]){
    const state=labels.taskStates?.[x.state]??states[x.state]??x.state;
    rows.push({at:x.at,label:state+' · '+x.goal});
  }
  for(const event of st.log??[])rows.push({at:event.at,label:labels[event.kind]||'自主活动'});
  return rows.sort((a,b)=>b.at-a.at).slice(0,60);
}
