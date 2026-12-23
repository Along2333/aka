export const poses = new Set(['browse-read','ponder','look','jot-note','sip-tea','write-diary','browse-forum','watch-video','music-sway','scroll-phone']);
const aliases = new Map([
  ...['bed','go-to-bed','上床','上床睡觉','睡觉','睡眠','打盹'].map(k=>[k,'sleep']),
  ...['wake-up','起床','醒来'].map(k=>[k,'wake']),
  ['站立','stand'], ['阅读','browse-read'], ['看书','browse-read'], ['发呆','look'], ['思考','ponder'],
]);

export function actionKey(value) {
  const key = value?.trim().toLowerCase();
  return aliases.get(key) ?? key;
}

// Only a direct wake command may cancel an active booking.
export function allowsAction({awake, reserved, held}, source, value) {
  const key = actionKey(value);
  if (reserved) return source === 'manual' && key === 'wake';
  if (held && source !== 'task' && source !== 'manual') return false;
  return awake || key === 'sleep' || key === 'stand' || key === 'wake';
}

export function dialogueLayer(awake, base, beat, locks = {}) {
  const act = actionKey(beat.act);
  const allowed = allowsAction({awake,...locks}, 'dialogue', act);
  const release = allowed && (act === 'wake' || act === 'stand');
  const sleep = allowed && act === 'sleep';
  const next = release || sleep ? null : allowed && poses.has(act) ? act : base;
  const free = allowed && !sleep && !next;
  return { sleep, release, next, gesture: free && !release ? act : null, move: free ? beat.move : null };
}
export function restingMood(affect, recent, elapsed) {
  if (elapsed < 45000 && ['joy','sad','blush','curious','calm','pout','smug'].includes(recent)) return recent;
  const energy = Number(affect.energy ?? 0.72);
  const valence = Number(affect.valence ?? 0.22);
  const arousal = Number(affect.arousal ?? 0.32);
  if (energy < .3) return 'calm';
  if (valence < -.20 && arousal >= .42) return 'pout';
  if (valence < -.20) return 'sad';
  if (valence > .42) return 'joy';
  return 'calm';
}

export function idleActPool(affect) {
  const energy = Number(affect?.energy ?? 0.72);
  const valence = Number(affect?.valence ?? 0.22);
  const arousal = Number(affect?.arousal ?? 0.32);
  if (energy < 0.35) {
    return ['sleepy', 'sip-tea', 'soft-sigh'];
  }
  if (valence < -0.20 && arousal >= 0.42) {
    return ['pout-stern', 'pout', 'soft-sigh'];
  }
  if (valence < -0.20) {
    return ['worried-soft', 'soft-sigh', 'ponder'];
  }
  if (valence > 0.40 && arousal > 0.50) {
    return ['gentle-cheer', 'music-sway', 'dance', 'smug'];
  }
  if (valence > 0.28) {
    return ['bright-expect', 'shy-fan', 'hands-to-cheeks', 'sip-tea', 'gentle-cheer'];
  }
  return ['sip-tea', 'browse-read', 'music-sway', 'jot-note', 'fan', 'look'];
}
