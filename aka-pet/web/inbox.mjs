// Reserve an ID before rendering. A crash between reservation and display may
// lose a nonessential bubble, but a lost acknowledgement must never replay it.
export function calmDesktop(area, fullscreen) {
  const idle=area?.idleSeconds;
  return Number.isFinite(idle) && idle>=12 && idle<900 && !fullscreen;
}
export function createInbox({ request, available, show, recheck, storage }) {
  let profile = '', generation = 0, running = false;
  const seen=new Map();
  function reserve(id){
    const key='aka.inbox.v1.'+profile;
    const entries=storage?JSON.parse(storage.getItem(key)||'[]'):(seen.get(key)||[]);
    if(!Array.isArray(entries))throw Error('invalid_delivery_cache');
    if(entries.includes(id))return false;
    const next=[id,...entries].slice(0,256);
    if(storage)storage.setItem(key,JSON.stringify(next));
    else seen.set(key,next);
    return true;
  }
  return {
    select(next) {
      if (next === profile) return;
      profile = next;
      generation++;
    },
    async poll() {
      if (running || !profile || !available()) return;
      running = true;
      const epoch = generation;
      try {
        const item = await request(profile, null);
        if (epoch !== generation || !available() || !item?.id || item.session !== 'desktop') return;
        if (recheck && !(await recheck())) return;
        if (epoch !== generation || !available()) return;
        if (reserve(item.id)) show(item.reply);
        await request(profile, item.id);
      } finally {
        running = false;
      }
    },
  };
}
