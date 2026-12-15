// Acknowledge only after rendering. A lost acknowledgement can be retried without
// showing the same bubble twice in this window.
export function createInbox({ request, available, show }) {
  let profile = '', generation = 0, running = false, displayed;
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
        if (displayed !== item.id) {
          show(item.reply);
          displayed = item.id;
        }
        await request(profile, item.id);
      } finally {
        running = false;
      }
    },
  };
}
