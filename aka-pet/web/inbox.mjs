export function calmDesktop(area, fullscreen) {
  const idle=area?.idleSeconds;
  return Number.isFinite(idle) && idle>=12 && idle<900 && !fullscreen;
}
export function createInbox({ request, available, show, recheck, storage }) {
  let profile = '', generation = 0, running = false;
  const seen=new Map();
  async function deliver(owner, item) {
    const key = 'aka.inbox.v1.' + owner;
    const entries = storage ? JSON.parse(storage.getItem(key) || '[]') : (seen.get(key) || []);
    if (!Array.isArray(entries)) throw Error('invalid_delivery_cache');
    const id = item.id;
    const pending = '?' + id;
    function store(list) {
      if (storage) storage.setItem(key, JSON.stringify(list));
      else seen.set(key, list);
    }
    if (entries.includes(id)) return request(owner, id);
    // An interrupted render is ambiguous. Do not replay or claim delivery.
    if (entries.includes(pending)) return request(owner, null, id);
    const keep = entries.slice(0, 255);
    store([pending, ...keep]);
    let visible;
    try {
      visible = await show(item.reply);
    } catch (error) {
      store(entries);
      throw error;
    }
    if (!visible) return request(owner, null, id);
    store([id, ...keep]);
    await request(owner, id);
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
        await deliver(profile, item);
      } finally {
        running = false;
      }
    },
  };
}

export function afterPaint(visible, frame = requestAnimationFrame) {
  if (!visible()) return Promise.resolve(false);
  return new Promise(resolve=>frame(()=>frame(()=>resolve(visible()))));
}

// Confirm only after each text segment has survived a paint opportunity.
// A later segment cannot stand in for an interrupted earlier segment.
export function speechReceipt(beats, deliver, frame = requestAnimationFrame) {
  const required = new Set(beats.flatMap((beat,i)=>beat.text.trim()?[i]:[]));
  let settled=false;
  function settle(ok) {
    if (settled) return;
    settled=true;
    deliver(ok);
  }
  return {
    stop:()=>settle(false),
    complete(index,visible) {
      if (settled || !required.has(index)) return;
      afterPaint(visible,frame).then(shown=>{
        if (settled) return;
        if (!shown) return settle(false);
        required.delete(index);
        if (!required.size) settle(true);
      });
    },
  };
}
