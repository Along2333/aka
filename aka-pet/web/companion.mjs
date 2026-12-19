import {companionLabels} from './companion-strings.mjs';

export function createCompanion(root,request,openSheet){
  let version=0,L=companionLabels('en');
  const find=id=>root.querySelector('#'+id);
  const element=(tag,cls,text)=>{
    const node=document.createElement(tag);
    node.className=cls;
    node.textContent=text??'';
    return node;
  };
  function button(label,handler){
    const node=element('button','btn btn--tinted',label);
    node.type='button';
    node.onclick=handler;
    return node;
  }
  function clear(){version++;root.replaceChildren();}
  function language(lang){L=companionLabels(lang);return L.title;}
  async function load(action={op:'get'}){
    const id=++version;
    if(action.op==='get')root.replaceChildren(element('p','footnote','…'));
    const valid=()=>id===version;
    try{
      const state=await request(action);
      if(!valid())return;
      render(state,valid);
    }catch(err){
      if(valid()){
        const status=find('growthStatus')||element('p','footnote');
        status.id='growthStatus';status.textContent=L.failed;root.prepend(status);
      }
    }
  }
  function render(st,valid){
    const expanded=new Set([...root.querySelectorAll('details[open]')].map(n=>n.id));
    const c=st.config;
    const makeSection=(key,items)=>{
      const details=element('details','group');
      details.id='section-'+key;
      details.open=expanded.has(details.id);
      details.append(element('summary','',L[key]+' · '+items.length));
      if(!items.length)details.append(element('p','footnote',L.empty));
      details.append(...items);
      root.append(details);
    };
    const row=(title,sub,actions=[])=>{
      const node=element('div','row'), main=element('div','row-main');
      main.append(element('div','row-title',title),element('div','row-sub',sub));
      node.append(main,...actions);
      return node;
    };
    const date=t=>new Date(t*1000).toLocaleString();
    const actions=(r,value,note=false)=>{
      const buttons=[],key=r.key;
      if(!note&&!r.active)buttons.push(button(L.confirm,()=>load({op:'approve',key})));
      buttons.push(button(L.edit,()=>{
        openSheet({title:L.edit,desc:r.topic||r.title,bodyHtml:'<textarea class="text-field" id="growthEdit" maxlength="180"></textarea>',confirmText:L.save,onConfirm:async()=>{
          const text=document.getElementById('growthEdit').value.trim();
          if(!valid()||!text)throw Error('invalid');
          await load({op:note?'fixNote':'edit',key,value:text});
        }});
        document.getElementById('growthEdit').value=value;
      }),button(L.remove,()=>openSheet({title:L.remove,desc:note?r.title:L.warning,confirmText:L.remove,onConfirm:()=>valid()&&load({op:note?'dropNote':'remove',key})})));
      return buttons;
    };
    const summary=days=>{
      const within=x=>days===1?x.day===st.day:x.at>=st.now-days*86400;
      const logs=st.log.filter(within),rows=st.rows.filter(within);
      return row(days===1?L.today:L.week,[L.changed+' '+rows.length,...['study','review','pursue'].map(k=>(k==='pursue'?L.work:L[k])+' '+logs.filter(x=>x.kind===k).length)].join(' · '));
    };
    const paused=st.quietUntil>st.now;
    const status=element('div','row-sub');status.id='growthStatus';status.setAttribute('role','status');
    const metric=(k,v)=>L[k]+' '+Math.round(100*(v??0))+'%';
    const quality=[st.affect?.moodLabel,metric('energy',st.affect?.energy),...['focus','curiosity','social'].map(k=>metric(k,st.activity?.[k]))].filter(Boolean);
    const caps={adaptive:5,calm:1,natural:4,lively:9};
    const mode={adaptive:'adaptive',quiet:'calm',normal:'natural',lively:'lively'};
    root.replaceChildren(status,row(quality.join(' · '),[L.sent+' '+st.sent+'/'+caps[mode[c.mode]],L.calls+' '+st.calls+'/'+c.calls,'Token '+st.tokens+'/'+c.tokens+(st.estimated?' ('+L.estimate+')':''),paused?date(st.quietUntil):''].filter(Boolean).join(' · '),
      [button(paused?L.resume:L.quiet,()=>load({op:'pause',minutes:paused?0:60})),button(L.reload,()=>load())]));
    root.append(summary(1),summary(7));
    const card=r=>row(r.topic+' · '+r.value,[r.day+' · '+(r.active?L.active:L.pending),r.scene,L.source+' · '+r.quote,...r.history.map(h=>h.day+' · '+h.value)].filter(Boolean).join('\n'),actions(r,r.value));
    makeSection('profile',st.rows.filter(r=>r.kind!=='shared').map(card));
    makeSection('shared',st.rows.filter(r=>r.kind==='shared').map(card));
    makeSection('projects',[...(st.projects||[]),...(st.selfModel?.interests||[]),...(st.seeds||[])].map(p=>row(p.title||p.topic,[p.note,p.progressNotes?.at(-1),p.nextStep].filter(Boolean).join('\n'))));
    makeSection('notes',st.notes.map(n=>row((n.note.term||n.title)+' · '+n.note.note,[n.note.day,n.corrected?L.confirm:L.pending,n.note.quote,n.url].join('\n'),actions(n,n.note.note,true))));
    const events={read:L.read,study:L.study,review:L.review,pursue:L.work,failed:L.error,read_failed:L.error,interrupted:L.pause,say:L.mode,silent:L.review,grow:L.changed};
    makeSection('events',st.log.slice(0,50).map(l=>row(events[l.kind]||L.events,date(l.at))));
    const form=element('form','group');
    form.id='growthForm';
    const input=(name,type,label,min,max)=>{
      const line=element('label','row',L[label||name]);
      const el=element(type==='select'?'select':type==='urls'?'textarea':'input',type==='checkbox'?'':type==='select'?'select-field':'text-field');
      el.name=name;
      if(type==='select'){
        for(const [key,k] of Object.entries(mode))el.add(new Option(L[k]+' · '+caps[k],key));
      }else if(type==='urls')el.rows=4;
      else el.type=type;
      if(type==='number'){el.min=min;el.max=max;el.required=true;}
      if(type==='checkbox')el.checked=c[name];else el.value=type==='urls'?c.urls.join('\n'):c[name];
      line.append(el);form.append(line);
    };
    root.append(element('p','section-label',L.settings),form);
    input('mode','select');input('learning','checkbox','learn');
    if(st.muted)form.append(button(L.restore,()=>load({op:'resumeLearning'})));
    input('subscribe','checkbox');
    form.append(element('p','footnote',L.note));
    input('urls','urls','source');input('onlyIdle','checkbox','idle');
    input('visits','number',null,1,12);input('pages','number',null,1,5);
    input('model','text');input('calls','number',null,0,200);input('tokens','number',null,0,10000000);
    const save=element('button','btn btn--prominent',L.save);save.type='submit';form.append(save);
    form.onsubmit=async e=>{
      e.preventDefault();
      const config={};
      for(const f of form.elements){
        if(!f.name)continue;
        config[f.name]=f.type==='checkbox'?f.checked:f.type==='number'?Number(f.value):f.name==='urls'?[...new Set(f.value.split(/\r?\n/).map(s=>s.trim()).filter(Boolean))]:f.value.trim();
      }
      await load({op:'save',config});
      if(find('growthStatus'))find('growthStatus').scrollIntoView?.({block:'nearest'});
    };
  }
  return {load,language,clear};
}
