const sprite = (part, x, y, size) =>
  `<image href="dafeiyu/${part}.png" x="${x}" y="${y}" width="${size}" height="${size}"/>`;

// Hit shapes follow their joints. Transparent padding in a texture must pass clicks through.
const arm = (side, x) => `
  <g id="arm${side}">
    ${sprite('sleeve', x - 38, 200, 76)}
    <ellipse data-zone="paw" cx="${x}" cy="239" rx="15" ry="32"/>
  </g>`;
const eye = (side, x, dir) => `
  <g transform="translate(${x} 180) scale(${dir} 1)">
    <g id="eye${side}">${sprite('eye', -27, -26, 52)}</g>
    <path id="lid${side}" stroke="#251e3b" stroke-linecap="round" stroke-width="3.1" fill="none"/>
  </g>`;
const drawing = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 360" fill="transparent">
 <ellipse id="shadow" cx="151" cy="346" rx="83" ry="9" fill="#233374" opacity=".16"/>
 <g id="berth" stroke="#31476c" stroke-width="4" stroke-linejoin="round">
  <rect x="15" y="230" width="288" height="113" rx="21" fill="#50759f"/>
  <path d="M18 322V165Q18 144 36 144Q52 144 52 165V322Z" fill="#88c8ea"/>
  <circle cx="35" cy="148" r="14" fill="#ffe4a7"/>
  <rect x="23" y="243" width="276" height="80" rx="25" fill="#d8ebfb"/>
  <rect x="22" y="176" width="137" height="101" rx="32" transform="rotate(-12 91 225)" fill="#fffaf3"/>
 </g>
 <g id="root">
  <g id="tail">
   ${sprite('tail', 161, 183, 146)}
   <path data-zone="tail" d="M176 271Q253 289 250 246Q225 236 237 200L265 215L293 197Q307 231 273 249Q274 325 199 316Z"/>
  </g>
  <g id="hair">${sprite('hair', 12, 31, 271)}
   <ellipse data-zone="body" cx="147" cy="204" rx="121" ry="83"/>
  </g>
  <g id="body">
   ${sprite('dress', 52, 173, 193)}
   <path data-zone="body" d="M110 199H187L197 244L235 281L219 310L188 325V345H107V325L64 300L60 279L98 245Z"/>
  </g>
  <g id="head">
   ${sprite('head', 24, 0, 244)}
   <ellipse data-zone="head" cx="148" cy="127" rx="89" ry="91"/>
   <path data-zone="ear" d="M31 170L60 141L69 184L30 179ZM221 180L237 109L251 115L246 146L267 174L254 181Z"/>
   <g id="face">
    ${eye('L', 115, -1)}${eye('R', 181, 1)}
    <g id="blush" fill="#ff7086"><ellipse cx="107" cy="196" rx="12" ry="6"/><ellipse cx="189" cy="196" rx="12" ry="6"/></g>
    <g id="mouth"><path d="M138 200 Q148 198 158 200 Q157 215 148 215 Q139 215 138 200" fill="#ad4b57" stroke="#7f3746" stroke-width="1.6"/>
     <path d="M141 208Q147 204 155 208Q148 220 141 208" fill="#ffaaa0"/></g>
    <path id="lip" stroke="#853945" stroke-width="2.1" stroke-linecap="round" fill="none"/>
   </g>
  </g>
  ${arm('L', 102)}${arm('R', 195)}
  <path id="heart" fill="#ff759f" stroke="#fff" stroke-width="3" d="M0 18C-38-5-11-25 0-10C11-25 38-5 0 18Z"/>
  <g id="sleep" stroke-linejoin="round" stroke="#fff" stroke-width="5" paint-order="stroke" font-family="sans-serif" font-weight="900" fill="#5986e0"><text font-size="23">z</text><text x="15" y="-14" font-size="30">Z</text></g>
  <path id="star" d="M0-20Q3-2 15 0Q3 2 0 20Q-3 2-15 0Q-3-2 0-20" fill="#ffce58" stroke="#fff" stroke-width="2"/>
 </g>
 <g id="quilt" stroke="#304c78" stroke-width="4" stroke-linejoin="round">
  <path d="M129 303Q158 260 166 216Q255 195 293 241Q307 265 298 315H135Z" fill="#6caee4"/>
  <path d="M148 302Q182 249 184 215Q186 203 172 201Q159 201 158 213Q151 256 122 295Z" fill="#f1fbff"/>
  <path d="M227 236Q227 263 252 260A20 20 0 1 1 227 236M273 252l4 9 10 3-10 4-4 10-4-10-10-4 10-3Z" fill="#ffedb9" stroke="none"/>
  <path d="M16 305Q67 292 142 306T303 303V335H16Z" fill="#6286b4"/>
  <path d="M24 336V347H47V336M270 336V347H293V336" fill="#42638d"/>
 </g>
</svg>`;

const clamp = (x, lo, hi) => Math.max(lo, Math.min(hi, x));
const activityPose = {
  'browse-read':'ponder', 'browse-forum':'look', 'watch-video':'look',
  'scroll-phone':'look', 'jot-note':'ponder', 'write-diary':'ponder', 'sip-tea':'hands-to-cheeks',
};
const gestures = new Set(['wave', 'wink', 'bow', 'nod', 'shake', 'gentle-cheer', 'hands-to-cheeks',
  'ponder', 'curtsy', 'surprised', 'flustered', 'dizzy', 'music-sway', 'dance', 'look', 'soft-sigh']);

export function mount(container) {
  container.innerHTML = drawing;
  const svg = container.firstElementChild;
  const parts = Object.fromEntries([...svg.querySelectorAll('[id]')].map(el => [el.id, el]));
  function set(key, attr, value) {
    if (parts[key].getAttribute(attr) !== value) parts[key].setAttribute(attr, value);
  }
  const n = x => x.toFixed(2);
  const pivot = (key, x, y, angle, sx=1, sy=1, dx=0, dy=0) =>
    set(key, 'transform', `translate(${n(x+dx)} ${n(y+dy)}) rotate(${n(angle)}) scale(${n(sx)} ${n(sy)}) translate(${-x} ${-y})`);
  const show = (key, value) => set(key, 'opacity', n(clamp(value, 0, 1)));
  let requested, observed="unknown";
  let gait, facing = 0, roll = 0, drag = 0, activity, gesture, started = 0, now = 0;
  return {
    setLocomotion(mode, direction) { gait = mode; facing = direction; },
    setRagdoll(angle) { roll = angle; },
    setDragVelocity(vx) { drag = clamp(vx * .012, -18, 18); },
    get observedPose(){return observed;},
    supportsPose(name){return ['stand','sleep'].includes(name)||gestures.has(activityPose[name]||name);},
    setActivity(name) {
      requested=name;
      if (Object.hasOwn(activityPose,name)) name=activityPose[name];
      if (name && !gestures.has(name)) { activity = null; return false; }
      activity = name;
      return true;
    },
    perform(name, sleep) {
      if (name === 'sleep') { sleep(true); return true; }
      if (!gestures.has(name)) return false;
      gesture = name;
      started = now;
      return true;
    },
    draw(p) {
      now = p.time;
      if (p.asleep) activity = null;
      if (p.asleep || p.held || now - started >= 1.6) gesture = null;
      observed=p.held||gait||gesture?'busy':p.asleep?'sleep':activity?requested:'stand';
      const age = now - started;
      const t = p.reduced ? 0 : now;
      const amount = gesture ? Math.min(1, age * 6, (1.6 - age) * 5) : 1;
      const act = name => !p.asleep && !p.held && (gesture || activity) === name ? amount : 0;
      const sway = Math.sin(t * 6) * (act('dance') + act('music-sway'));
      const step = gait ? Math.sin(t * (gait === 'run' ? 15 : 9)) : 0;
      const bow = act('bow') + act('curtsy') + act('soft-sigh') * .6;
      const tuck = act('hands-to-cheeks');
      const cheer = act('gentle-cheer');
      const wave = Math.max(p.wave, act('wave') * (1 + .12 * Math.sin(t * 15)));
      const ponder = act('ponder');
      const bob = p.bob * .42 + 7 * bow + 4 * act('nod') * Math.sin(9*t);
      const tilt = p.tilt + 6*sway - 5*ponder + 9*act('dizzy')*Math.sin(t*9);
      const height = p.height + 5*Math.abs(step) + 6*Math.abs(sway) + act('surprised')*9;
      pivot('root',148,342,roll - drag + facing*3 + 2*step,1+p.squash*.025,1-p.squash*.04-.055*p.sleep,0,-height);
      show('berth',p.sleep);
      show('quilt',p.sleep);
      if (p.asleep) {
        const breath = 1.5*Math.sin(t*1.9);
        set('root','transform', 'translate(108 '+n(209+breath)+') rotate(-73) scale(.68) translate(-148 -143)');
      }
      pivot('shadow',151,346,0,1-height*.006,1);
      show('shadow',.16-height*.003);
      pivot('tail',204,296,p.tail*.52+step*7+drag+4*sway,1,1,0,bob*.4);
      pivot('hair',148,111,tilt*.56 + p.scarf*.27 + step*3,1,1,0,bob);
      pivot('body',148,344,step*2,1,1-.003*bob);
      pivot('head',148,210,tilt,1,1,p.lookX*3 + 6*act('shake')*Math.sin(15*t),bob);
      pivot('armL',102,214, -24 + 159*wave + 180*cheer + 207*tuck + 16*step - p.lift*45 + 10*sway,1,1,-9*wave,bob*.5 + 33*tuck);
      pivot('armR',195,214, 24 - 180*cheer - 207*tuck - 239*ponder - 16*step + p.lift*45 + 10*sway,1,1,-2*ponder,bob*.5 + 33*tuck+29*ponder);
      pivot('face',148,180,0,1,1,p.lookX*2+act('look')*3*Math.sin(t*3),p.lookY*1.5);
      for (const side of ['L','R']) {
        const closed = clamp(Math.max(p.shut, cheer, bow, side === 'L' ? act('wink') : 0),0,1);
        pivot('eye'+side,0,0,0,1,1-closed,p.lookX*(side==='L'?-1:1),0);
        show('eye'+side,(1-closed)*3);
        set('lid'+side,'d',`M-15 1Q0 ${n(12-30*Math.max(p.smile,cheer,act('wink')))} 15 1l4 -3`);
        show('lid'+side,(closed-.58)*3);
      }
      show('blush',.45*Math.max(p.blush,tuck,act('flustered')));
      const mouth = Math.max(p.mouth,cheer*.72,act('surprised')*.8);
      pivot('mouth',148,200,0,1,Math.max(.01,mouth));
      show('mouth',mouth*5);
      show('lip',1-mouth*5);
      set('lip','d', p.sad>.4 ? 'M141 204Q148 197 155 204' : 'M141 200Q148 206 155 200');
      for (const [key, strength, x, y] of [['heart',Math.max(tuck,p.blush),252,66],['sleep',p.sleep,236,72],['star',Math.max(cheer,p.smile-p.blush),49,92]]) {
        set(key,'transform',`translate(${x} ${n(y+4*Math.sin(t*3))}) rotate(${n(10*Math.sin(t*2))})`);
        show(key,strength);
      }
    },
    hit(element) { return element?.closest('[data-zone]')?.dataset.zone ?? null; },
    destroy() { svg.remove(); },
  };
}
