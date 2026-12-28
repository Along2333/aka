// Whole-character frames and timings by YunYueSama. See THIRD_PARTY_LICENSES.md.
import { poses } from './continuity.mjs';

const aliases = new Map(Object.entries({
  'gentle-wave': 'wave', 'palm-out': 'wave', 'gentle-cheer': 'happy',
  'hands-to-cheeks': 'stretch', 'music-sway': 'hum', 'bright-expect': 'proud',
  'browse-read': 'dictionary', 'browse-forum': 'review', 'watch-video': 'waiting',
  'scroll-phone': 'review', 'write-diary': 'recheck', 'jot-note': 'recheck',
  'type-comment': 'recheck', 'sip-tea': 'rest', 'peek-screen': 'peek',
  'gentle-startle': 'surprise', 'soft-sigh': 'sad', 'worried-soft': 'sorry',
  'lower-head': 'sorry', 'hand-to-chest': 'curtsy', 'reach-out': 'stretch',
  look: 'shift', ponder: 'think', thinking: 'think', focus: 'review',
  nod: 'understood', shake: 'protest', bow: 'curtsy', hop: 'jump', flap: 'jump',
  twirl: 'tail-sway', spin: 'turn', surprised: 'surprise', flustered: 'shock',
  dizzy: 'shock', smug: 'proud', angry: 'protest', shy: 'curtsy', blush: 'curtsy',
  curious: 'peek', joy: 'happy', scared: 'shock', excited: 'happy', sigh: 'sad',
  sleepy: 'rest', sit: 'rest', worried: 'sad', confused: 'think', neutral: 'idle',
  '招手': 'wave', '吃饭': 'meal-break', '伸懒腰': 'stretch', '摇尾巴': 'tail-sway',
}));

// The source numbers its original drawings sparsely. Only the packed cell
// index addresses both the WebP sheet and the corresponding 64x64 hit mask.
export function sequences({ atlases, clips }) {
  const result = new Map();
  for (const [name, clip] of Object.entries(clips)) {
    const frames = clip.frames.map(([sheet, original], index) => ({
      sheet, cell: atlases[sheet].frames.indexOf(original), ms: clip.times[index],
    }));
    result.set(name, frames);
  }
  const idle = result.get('idle')[0];
  result.set('wink', [0, 2, 1, 2, 0].map((cell, i) => ({
    ...idle, cell, ms: [80, 65, 115, 65, 80][i],
  })));
  result.set('rest', result.get('sleep').slice(0, 8));
  for (const side of ['left', 'right']) {
    // The turn sheets start facing sideways and finish facing the viewer.
    const stop = result.get('stop-' + side);
    result.set('start-' + side, stop.slice().reverse());
  }
  result.set('turn', [...result.get('start-right'), ...result.get('stop-right')]);
  for (const gait of ['walk', 'run']) {
    const cycle = result.get('right').map(f => ({ ...f, ms: gait === 'run' ? f.ms / 1.55 : f.ms }));
    result.set(gait, [...result.get('start-right'), ...cycle, ...result.get('stop-right')]);
  }
  return result;
}

const moods = new Set(['wave', 'joy', 'sad', 'blush', 'curious', 'hop', 'twirl']);
const resolve = name => aliases.get(name) ?? name;
const clamp = (x, lo, hi) => Math.max(lo, Math.min(hi, x));

export function createPlayer(manifest) {
  const clips = sequences(manifest);
  let base, gesture, gait, direction, sleeping = false, held = false;
  let current, index = 0, elapsed = 0, last = 0, lastPlay = 0;
  let observed = 'unknown', nextShift = 6;

  function start(name, loop = false, hold = false) {
    current = { name, frames: clips.get(name), loop, hold };
    index = elapsed = 0;
  }
  function resume() {
    if (gait) start(direction, true);
    else if (base) start(resolve(base), base === 'music-sway', true);
    else start('idle', true);
  }
  function play(name) {
    gesture = name;
    start(resolve(name));
  }
  function finish() {
    if (current.loop) index = 0;
    else if (current.hold) {
      index = current.frames.length - 1;
      elapsed = 0;
    } else {
      gesture = null;
      resume();
    }
  }
  start('idle', true);

  return {
    get observedPose() { return observed; },
    get animating() {
      return current.name !== 'idle' && !(current.hold && index === current.frames.length - 1);
    },
    supportsPose(name) {
      return name === 'stand' || name === 'sleep' || clips.has(resolve(name));
    },
    setLocomotion(mode, facing) {
      const previous = direction;
      gait = mode;
      gesture = null;
      if (gait) {
        direction = facing < 0 ? 'left' : 'right';
        start('start-' + direction);
      } else if (previous) {
        start('stop-' + previous);
        direction = null;
      }
    },
    setActivity(name) {
      if (name && !clips.has(resolve(name))) return false;
      base = poses.has(name) ? name : null;
      gesture = null;
      if (current.name === 'wake' && (!name || base)) return true;
      if (!sleeping && !held && !gait) {
        if (name && !base) play(name);
        else if (!base || current.name !== resolve(base) || !current.hold) resume();
      }
      return true;
    },
    perform(name, sleep) {
      if (name === 'sleep') { sleep(true); return true; }
      if (!clips.has(resolve(name))) return false;
      if (!sleeping && !held && !gait) play(name);
      return true;
    },
    step(p, ready) {
      const dt = last ? clamp(p.time - last, 0, .1) : 0;
      last = p.time;
      const fresh = lastPlay !== p.playId;
      lastPlay = p.playId;
      if (p.asleep !== sleeping) {
        sleeping = p.asleep;
        gesture = base = null;
        start(sleeping ? 'sleep' : 'wake', false, sleeping);
      } else if (p.held !== held) {
        gesture = null;
        start(p.held ? 'drag' : 'land', false, p.held);
      } else if (!sleeping && !held && !gait && !gesture) {
        if (fresh && moods.has(p.action) && current.name !== 'wake') play(p.action);
        else if (!base && current.name === 'idle' && !p.reduced && !p.speaking && p.time >= nextShift) {
          nextShift = p.time + 7;
          start('shift');
        }
      }
      held = p.held;
      const speed = gait === 'run' && current.name === direction ? 1.55 : 1;
      if (!ready(current.frames[index].sheet)) return null;
      elapsed += dt * 1000 * speed;
      while (elapsed >= current.frames[index].ms) {
        elapsed -= current.frames[index].ms;
        if (++index === current.frames.length) finish();
      }
      let frame = current.frames[index];
      if (p.reduced && current.name !== 'idle') {
        const lastFrame = current.frames.length - 1;
        frame = current.frames[current.hold ? lastFrame : Math.floor(lastFrame / 2)];
      }
      if (current.name === 'idle') {
        frame = { ...frame, cell: p.shut >= .7 ? 1 : p.shut >= .28 ? 2 : 0 };
      }
      if (!ready(frame.sheet)) return null;
      const transition = current.name === 'wake' || current.name.startsWith('stop-') || current.name === 'land';
      observed = held || gait || gesture || transition ? 'busy' : sleeping ? 'sleep' : base || 'stand';
      return { ...frame, name: current.name, flip: current.name === 'left' };
    },
  };
}

const url = file => new URL('dafeiyu/' + file, import.meta.url);
const zones = ['body', 'head', 'ear', 'tail', 'paw'];

// Coordinates are in the unmirrored source cell. The overlay and canvas
// share a transform, so turning around also moves the clickable silhouette.
function zone(sheet, cell, x, y) {
  if (sheet === 'inbetween-sleep' && cell >= 9) return x < 33 ? 'head' : 'body';
  if (sheet === 'inbetween-walk') {
    if (x < 18 && y > 30) return 'tail';
    return y < 33 ? 'head' : 'body';
  }
  if (sheet === 'dense-wave' && x >= 15 && x <= 25 && y > [39,35,31,28,26,25,26,27,29,32,35,39][cell] - 3 && y < 46) return 'paw';
  if (x >= 43 && y >= 41) return 'tail';
  if (y >= 21 && y < 30 && (x < 21 || x > 40)) return 'ear';
  if (y < 34) return 'head';
  if (y <= 46 && x >= 18 && x <= 43 && (x <= 27 || x >= 34)) return 'paw';
  return 'body';
}

export function hitPaths(masks, offset, sheet, cell) {
  const paths = Object.fromEntries(zones.map(key => [key, '']));
  const start = (offset + cell) * 512;
  for (let y = 0; y < 64; y++) {
    let from = 0, previous;
    for (let x = 0; x <= 64; x++) {
      const filled = x < 64 && (masks[start + y * 8 + (x >> 3)] & (1 << (x & 7)));
      const key = filled ? zone(sheet, cell, x, y) : null;
      if (key === previous) continue;
      if (previous) paths[previous] += `M${from} ${y}H${x}v1H${from}Z`;
      previous = key;
      from = x;
    }
  }
  return paths;
}

export async function mount(container) {
  const [manifest, masks] = await Promise.all([
    fetch(url('manifest.v4.json')).then(r => r.json()),
    fetch(url('hitmasks.bin')).then(r => r.arrayBuffer()).then(b => new Uint8Array(b)),
  ]);
  const player = createPlayer(manifest);
  const cache = new Map();
  function sheet(name) {
    let image = cache.get(name);
    if (image) cache.delete(name);
    else {
      image = new Image();
      image.src = url(name + '-512.webp').href;
    }
    cache.set(name, image);
    // Keep the neutral pose available when a one-shot animation ends.
    if (cache.size > 4) cache.delete([...cache.keys()].find(key => key !== 'idle-front'));
    return image;
  }
  await sheet('idle-front').decode();
  const ready = name => {
    const img = sheet(name);
    return img.complete && img.naturalWidth > 0;
  };
  const root = document.createElement('div');
  root.className = 'whale';
  root.innerHTML = `<div class="whale-shadow"></div>
    <div class="whale-frame">
      <canvas width="512" height="512"></canvas>
      <svg viewBox="0 0 64 64" fill="transparent" xmlns="http://www.w3.org/2000/svg">
        ${zones.map(key => `<path data-zone="${key}"/>`).join('')}
      </svg>
    </div>`;
  const body = root.querySelector('.whale-frame');
  const shadow = root.querySelector('.whale-shadow');
  const ctx = root.querySelector('canvas').getContext('2d');
  const targets = [...root.querySelectorAll('[data-zone]')];
  let roll = 0, drag = 0, displayed = -1;
  container.replaceChildren(root);
  return {
    supportsPose: player.supportsPose,
    setActivity: player.setActivity,
    perform: player.perform,
    setLocomotion: player.setLocomotion,
    get observedPose() { return player.observedPose; },
    get animating() { return player.animating; },
    setRagdoll(angle) { roll = angle; },
    setDragVelocity(vx) { drag = clamp(vx * .012, -18, 18); },
    draw(p) {
      const frame = player.step(p, ready);
      if (!frame) return;
      const { sheet: name, cell, flip } = frame;
      if (frame.name.startsWith('start-') || frame.name === 'walk' || frame.name === 'run') {
        sheet('inbetween-walk');
      }
      const { offset, columns } = manifest.atlases[name];
      if (displayed !== offset + cell) {
        const x = cell % columns * 512;
        const y = Math.floor(cell / columns) * 512;
        ctx.clearRect(0, 0, 512, 512);
        ctx.drawImage(sheet(name), x, y, 512, 512, 0, 0, 512, 512);
        const paths = hitPaths(masks, offset, name, cell);
        for (const el of targets) el.setAttribute('d', paths[el.dataset.zone]);
        displayed = offset + cell;
      }
      const rest = frame.name === 'idle';
      const height = frame.name === 'jump' ? 0 : p.height;
      const breath = p.reduced ? 0 : p.asleep ? Math.sin(p.time * 1.9) : p.bob;
      const tilt = roll - drag + (rest ? p.tilt * .5 + p.lookX * 1.5 : 0);
      const scale = 1 - .0025 * breath - .025 * p.squash;
      body.style.transform = `translateY(${-height / 4.3}%) rotate(${tilt}deg) scale(${flip ? -1 : 1},${scale})`;
      shadow.style.opacity = String(Math.max(0, .16 - height * .003));
    },
    hit(element) { return element?.closest('[data-zone]')?.dataset.zone ?? null; },
    destroy() { root.remove(); cache.clear(); },
  };
}
