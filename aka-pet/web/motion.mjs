// Dimensionless pose and named reactions. Renderers map these channels to their own bones.
import { poses } from './continuity.mjs';

function implicitMood(name) {
  if (poses.has(name)) return 'calm';
  if (name === 'soft-sigh' || name === 'worried-soft') return 'sad';
  if (name === 'gentle-cheer' || name === 'dance') return 'joy';
  if (name === 'gentle-wave') return 'wave';
}

export const reactions = Object.freeze({
  ear: 'curious', head: 'blush', body: 'hop', paw: 'wave', tail: 'twirl',
});
const duration = { curious: 1.6, blush: 1.8, wave: 1.8, twirl: 1.45, hop: .75, joy: 2.4, sad: 2.8, calm: 2.2 };
const clamp = (x, lo, hi) => Math.max(lo, Math.min(x, hi));

const moods = { 平静:'calm', 开心:'joy', 好奇:'curious', 难过:'sad', 害羞:'blush', 挥手:'wave' };
const moodNames = ['joy','curious','calm','sad','blush','wave', ...Object.keys(moods)].join('|');
const moodCue = new RegExp(String.raw`^\[(${moodNames})\]\s*`, 'i');
const trailingCues = new RegExp(String.raw`(?:\s*\[(?:${moodNames}|act:[^\]]{1,32}|(?:move|run):(?:left|center|right|x=\d{1,5}))\])+\s*$`, 'i');

export function presentation(text, previousMood = 'calm') {
  let rest = text;
  let mood = previousMood;
  let act;
  let move;
  // Parse leading [mood], [act:...], [move:...] in any order
  for (let i = 0; i < 4; i++) {
    const marker = moodCue.exec(rest);
    if (marker) {
      mood = moods[marker[1]] ?? marker[1].toLowerCase();
      rest = rest.slice(marker[0].length);
      continue;
    }
    const bare = /^\[([a-z][a-z-]*)\]\s*/.exec(rest);
    const implicit = bare && implicitMood(bare[1]);
    if (implicit) {
      mood = implicit;
      rest = rest.slice(bare[0].length);
      continue;
    }
    const actCue = /^(?:\[act:([^\]]{1,32})\]|【([^】]{1,24})】)\s*/i.exec(rest);
    if (actCue) {
      const key = (actCue[1] ?? actCue[2]).trim();
      if (actCue[2] && Object.hasOwn(moods, key)) mood = moods[key];
      else act = key;
      rest = rest.slice(actCue[0].length);
      continue;
    }
    const mv = /^\[(move|run):(left|center|right|x=\d{1,5})\]\s*/i.exec(rest);
    if (mv) {
      const gait = mv[1].toLowerCase() === 'run' ? 'run' : 'walk';
      const raw = mv[2].toLowerCase();
      const target = raw.startsWith('x=') ? Number(raw.slice(2)) : raw;
      move = { gait, target };
      rest = rest.slice(mv[0].length);
      continue;
    }
    break;
  }
  // Replies can put a cue sequence after the sentence.
  const tail = trailingCues.exec(rest);
  if (tail && tail.index > 0) {
    const suffix = presentation(tail[0].trim(), mood);
    mood = suffix.mood;
    act ??= suffix.act;
    move ??= suffix.move;
    rest = rest.slice(0, tail.index);
  }
  const out = { mood, text: rest };
  if (act) out.act = act;
  if (move) out.move = move;
  return out;
}

export class Motion {
  constructor(reduced = false) {
    this.reduced = reduced;
    this.playId = 0;
    this.time = this.age = this.length = this.height = this.velocity = this.talking = 0;
    this.awake = true;
    this.held = this.busy = false;
    this.pose = {};
    this.speed = {};
    this.look = [0, 0];
    this.step(.016);
  }
  gaze(x, y) {
    this.look = [clamp(x, -1, 1), clamp(y, -1, 1)];
  }
  sleep(value) {
    this.awake = !value;
    this.length = this.talking = 0;
    if (!value) this.play('wave');
  }
  grab(value) {
    this.held = value;
    this.awake = true;
    this.length = 0;
    if (value) this.velocity = 0;
  }
  play(action, speech = 0, stationary = false) {
    if (this.held || !Object.hasOwn(duration, action)) return;
    this.awake = true;
    this.action = action;
    this.playId++;
    this.age = 0;
    this.length = duration[action];
    this.talking = speech;
    if (!stationary && !this.reduced && ['hop', 'joy', 'twirl'].includes(action) && this.height === 0)
      this.velocity = action === 'hop' ? 296 : 210;
  }
  get active() {
    return this.held || this.busy || this.talking > 0 || this.age < this.length || this.height > 0;
  }
  step(elapsed) {
    const dt = clamp(elapsed, 0, .1);
    const count = Math.ceil(dt * 120);
    for (let i = 0; i < count; i++) this.integrate(dt / count);
    return this.pose;
  }
  integrate(dt) {
    const t = this.time += dt;
    this.age += dt;
    this.talking = Math.max(0, this.talking - dt);
    const r = this.reduced ? 0 : 1;
    if (this.held) {
      this.height += (23 * r - this.height) * (1 - Math.exp(-17 * dt));
    } else if (this.height > 0 || this.velocity > 0) {
      this.velocity -= 1340 * dt;
      this.height += this.velocity * dt;
      if (this.height <= 0) {
        this.height = 0;
        this.speed.squash = -this.velocity * .048;
        this.velocity = this.velocity < -110 ? -this.velocity * .23 : 0;
      }
    }
    const a = this.age < this.length ? this.action : '';
    const end = clamp((this.length - this.age) * 4, 0, 1);
    const w = name => a === name ? end : 0;
    const nap = Number(!this.awake);
    const smile = Math.max(w('joy'), w('blush'), w('wave'), w('twirl'));
    const peek = Math.max(w('curious'), this.busy ? 1 : 0);
    const droop = w('sad');
    const lift = this.held ? 1 : clamp(this.height / 24, 0, 1);
    const blink = clamp(1 - Math.abs((t + .27 * Math.sin(t)) % 3.8 - 3.46) * 12, 0, 1);
    const breathing = Math.sin(t * (nap ? 1.9 : 2.55));
    const sway = Math.sin(t * 1.65) * r;
    const targets = {
      squash: 0, tilt: this.held ? 5 * this.look[0] : sway * 1.4 + 7 * w('blush') - 10 * peek + 8 * nap,
      lookX: this.look[0] * (1 - nap), lookY: this.look[1] * (1 - nap),
      bob: r * breathing * 2.2 + nap * 18 + droop * 5,
      earL: -nap * 24 - droop * 28 + peek * 13 + r * 13 * Math.pow(Math.max(0, Math.cos(t * 1.32)), 60),
      earR: nap * 26 + droop * 24 + peek * 21 - smile * 9 - lift * 10,
      wave: w('wave') * (1 + r * .14 * Math.sin(this.age * 15)),
      lift, sleep: nap, sad: droop, smile, blush: w('blush'),
      shut: Math.max(nap, blink, smile, w('calm') * .34),
      mouth: nap ? 0 : this.talking > 0 ? .65 + r * Math.sin(t * 22) * .32 : smile * .76 + peek * .55,
      tail: nap * 26 + (1 - nap) * (sway * 8 + r * w('twirl') * Math.sin(this.age * 13) * 24 - lift * 15),
      scarf: -sway * 5 + lift * 24 + Math.min(0, this.velocity * .07),
    };
    for (const [name, target] of Object.entries(targets)) {
      this.pose[name] ??= target;
      this.speed[name] ??= 0;
      const rate = name === 'shut' ? 55 : ['squash', 'mouth', 'wave'].includes(name) ? 33 : 17;
      const damping = ['scarf', 'tail','earL','earR','squash'].includes(name) ? 1.02 : 1.75;
      this.speed[name] += ((target - this.pose[name]) * rate * rate - this.speed[name] * rate * damping) * dt;
      this.pose[name] += this.speed[name] * dt;
    }
    Object.assign(this.pose, { height: this.height, time: t, action: a, busy: this.busy, reduced: this.reduced,
      playId:this.playId, held:this.held, asleep:!this.awake, speaking:this.talking > 0 });
  }
}
