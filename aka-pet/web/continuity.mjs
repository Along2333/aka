export const poses = new Set(['browse-read','ponder','look','jot-note','sip-tea','write-diary','browse-forum','watch-video','music-sway','scroll-phone']);
export function dialogueLayer(awake, base, beat) {
  const act = beat.act?.trim().toLowerCase();
  const wake = ['wake','wake-up','起床','醒来'].includes(act);
  const release = wake || act === 'stand' || act === '站立';
  const next = release ? null : awake && poses.has(act) ? act : base;
  const free = (awake || release) && !next;
  return { release, next, gesture: free && !release ? beat.act : null, move: free ? beat.move : null };
}
export function restingMood(affect, recent, elapsed) {
  if (elapsed < 45000 && ['joy','sad','blush','curious','calm'].includes(recent)) return recent;
  if (affect.energy < .3) return 'calm';
  if (affect.valence < -.22) return 'sad';
  if (affect.valence > .42) return 'joy';
  return 'calm';
}
