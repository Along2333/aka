// The drawing and its joint anchors belong to this skin alone.
const drawing = `
<svg viewBox="0 0 320 308" xmlns="http://www.w3.org/2000/svg" stroke-linecap="round" stroke-linejoin="round">
<defs>
 <linearGradient id="fur" x1=".4" y1="0" x2=".55" y2="1">
  <stop stop-color="#ffd9c4"/><stop offset=".42" stop-color="#ff9b73"/><stop offset=".78" stop-color="#ec634e"/><stop offset="1" stop-color="#c93e3e"/>
 </linearGradient>
 <linearGradient id="ear" x1="0" y1="0" x2=".8" y2=".95"><stop stop-color="#5c2838"/><stop offset=".52" stop-color="#b64f61"/><stop offset="1" stop-color="#ffd5c8"/></linearGradient>
 <linearGradient id="ocean" x1="0" y1="0" x2=".3" y2="1"><stop stop-color="#5a67b8"/><stop offset=".52" stop-color="#3c4287"/><stop offset="1" stop-color="#272959"/></linearGradient>
 <linearGradient id="iris" x1=".5" y1="0" x2=".5" y2="1"><stop stop-color="#4d2010"/><stop offset=".48" stop-color="#c86b1c"/><stop offset="1" stop-color="#ffd966"/></linearGradient>
 <linearGradient id="gold" x1="0" y1=".1" x2=".8" y2=".9"><stop stop-color="#fffbc2"/><stop offset=".46" stop-color="#ffda75"/><stop offset="1" stop-color="#fa8c45"/></linearGradient>
 <radialGradient id="rose"><stop stop-color="#ff6b78" stop-opacity=".82"/><stop offset="1" stop-color="#ff9e8e" stop-opacity="0"/></radialGradient>
 <radialGradient id="shade"><stop stop-color="#4a2229" stop-opacity=".42"/><stop offset="1" stop-color="#9e5a63" stop-opacity="0"/></radialGradient>
 <path id="star" d="M0 -11 Q1 -2 9 0 Q1 2 0 11 Q-2 2 -9 0 Q-1 -2 0 -11"/>
 <g id="snow" fill="none" stroke="currentColor" stroke-width="2">
  <path id="axis" d="M0 -12V12M-3 -9L0 -6L3 -9M-3 9L0 6L3 9"/>
  <use href="#axis" transform="rotate(60)"/><use href="#axis" transform="rotate(120)"/>
 </g>
 <g id="earShape">
  <path d="M57 109C47 97 38 59 46 22Q48 11 58 15Q92 27 121 74L88 113Z" fill="url(#fur)" stroke="#424478" stroke-width="4"/>
  <path d="M63 93Q49 62 56 31Q75 36 101 77Z" fill="url(#ear)" stroke="#af75a3" stroke-width="2.7"/>
  <path d="M60 44Q79 55 88 75L101 77Q76 37 56 31Z" fill="#da85b5" opacity=".58"/>
  <path d="M66 104Q52 87 56 65L69 75L68 61Q88 69 92 93Z" fill="#fff" stroke="#c9c8ef" stroke-width="2.4"/>
  <path d="M48 52Q46 36 52 23" stroke="white" stroke-width="4" fill="none"/>
 </g>
 <g id="pupil">
  <ellipse rx="15.8" ry="20.6" fill="url(#iris)" stroke="#292955" stroke-width="3"/>
  <ellipse cy="-4" rx="10" ry="14" fill="#20204a"/>
  <path d="M-11 9Q-3 19 10 10Q3 23 -8 15Z" fill="#94f7ff"/>
  <circle cx="-5" cy="-10" r="6" fill="white"/><circle cx="6" cy="-3" r="2.6" fill="white"/>
  <use href="#star" transform="translate(5 11) scale(.45)" fill="#fff9cd"/>
 </g>
 <g id="paw">
  <path d="M-8 -16C-17 -7 -18 17 -14 27C-10 41 12 41 15 26C18 14 12 -10 8 -14" fill="url(#fur)" stroke="#424478" stroke-width="3.5"/>
  <path d="M-10 21C-10 35 10 35 11 22" fill="#fff"/>
  <path d="M-5 35L-5 30M4 35L4 30" stroke="#9594cd" stroke-width="2"/>
 </g>
 <g id="foot">
  <path d="M-20 5C-21 -12 7 -21 19 -4Q30 16 6 16C-5 16 -20 18 -20 5" fill="url(#fur)" stroke="#424478" stroke-width="3.5"/>
  <path d="M-9 12V7M0 14V8" stroke="#999ed6" stroke-width="2.2"/>
 </g>
</defs>
<ellipse id="shadow" cx="155" cy="282" rx="119" ry="18" fill="url(#shade)" pointer-events="none"/>
<g id="root">
 <g id="tail" data-zone="tail">
  <path d="M176 250C212 207 264 208 256 150L269 160Q282 148 284 129C316 170 309 245 261 267Q222 286 179 265Z" fill="url(#fur)" stroke="#424478" stroke-width="4"/>
  <path d="M179 251Q217 209 247 193L244 216L267 202L263 226L287 215Q270 261 220 265Z" fill="#fff5ea"/>
  <path d="M192 254Q233 251 249 231L243 245L266 236Q240 263 207 260Z" fill="#ffd9c4"/>
  <path d="M276 172Q286 161 286 151Q295 163 295 180" stroke="#fff" stroke-width="5" fill="none"/>
  <use href="#star" fill="#fff" transform="translate(271 191) scale(.7)"/>
 </g>
 <g id="torso" data-zone="body">
  <path d="M105 175C91 196 82 215 85 243Q70 260 95 270L194 270Q218 263 205 242Q211 212 184 174Z" fill="url(#fur)" stroke="#424478" stroke-width="4"/>
  <path d="M144 207C109 203 107 271 143 269C182 269 183 206 144 207" fill="white"/>
  <g id="footL"><use href="#foot" x="103" y="261"/></g>
  <g id="footR"><use href="#foot" transform="translate(186 261) scale(-1 1)"/></g>
  <g id="armL" data-zone="paw"><use href="#paw" transform="translate(117 217)"/></g>
  <g id="armR" data-zone="paw"><use href="#paw" transform="translate(173 217) scale(-1 1)"/></g>
  <g id="scarf">
   <path d="M115 196C94 229 70 240 40 228L47 245L33 251C65 268 120 246 131 207Z" fill="url(#ocean)" stroke="#344184" stroke-width="3.5"/>
   <path d="M59 236L55 255M68 237L65 256" stroke="#a0f6ff" stroke-width="4"/>
   <use href="#snow" transform="translate(86 239) scale(.66) rotate(10)" color="#f4ffff"/>
  </g>
  <path d="M93 175Q74 193 96 207Q144 229 196 204Q214 192 194 173Z" fill="url(#ocean)" stroke="#344184" stroke-width="4"/>
  <path d="M98 198Q133 216 184 199" fill="none" stroke="#86e9ff" stroke-width="3"/>
  <g id="charm">
   <circle cx="145" cy="217" r="13.5" fill="url(#gold)" stroke="#744970" stroke-width="3"/>
   <circle cx="145" cy="217" r="8.7" fill="#394591"/>
   <use href="#star" transform="translate(145 217) scale(.8)" fill="#fff6bf"/>
  </g>
 </g>
 <g id="head" data-zone="head">
  <g id="earL" data-zone="ear"><use href="#earShape"/></g>
  <g id="earR" data-zone="ear"><use href="#earShape" transform="translate(290 0) scale(-1 1)"/></g>
  <path d="M53 126C55 86 90 56 130 54Q125 48 115 46Q136 40 149 49Q156 39 171 41L162 55C209 60 234 89 237 125L247 118Q248 137 237 147L249 145C240 166 223 178 202 184C171 200 110 199 84 182Q51 174 40 146L54 149Q42 138 42 118Z" fill="url(#fur)" stroke="#424478" stroke-width="4"/>
  <path d="M60 120Q65 86 96 72M106 68L114 65" stroke="white" stroke-width="6" fill="none"/>
  <path d="M52 148Q86 161 116 146C137 137 156 138 176 147Q209 161 236 144Q229 161 213 167L221 168Q149 213 70 167L80 167Q62 163 52 148Z" fill="#fff"/>
  <g id="face">
   <g id="brows" stroke="#777caf" fill="none" stroke-width="3.7">
    <path id="browL" d="M91 106Q98 100 107 102"/><path id="browR" d="M183 102Q192 100 199 106"/>
   </g>
   <g id="eyes">
    <g id="eyeL"><use href="#pupil" x="103" y="133"/></g>
    <g id="eyeR"><use href="#pupil" x="187" y="133"/></g>
    <path d="M88 123Q91 114 104 114M90 121L83 117M202 123Q199 114 186 114M200 121L207 117" stroke="#292955" stroke-width="4" fill="none"/>
   </g>
   <g id="lids" fill="none" stroke="#34325e" stroke-width="5">
    <path id="lidL"/><path id="lidR"/>
   </g>
   <g id="cheeks">
    <ellipse cx="78" cy="155" rx="23" ry="13" fill="url(#rose)"/>
    <ellipse cx="212" cy="155" rx="23" ry="13" fill="url(#rose)"/>
    <path d="M71 157L74 153M78 157L81 153M208 157L211 153M215 157L218 153" stroke="#f482a0" stroke-width="2"/>
   </g>
   <path d="M139 144Q145 141 151 144Q151 150 145 151Q140 150 139 144" fill="#413553"/>
   <g id="mouth">
    <path d="M135 157Q145 151 155 157Q155 171 145 171Q135 171 135 157Z" fill="#883c67" stroke="#493453" stroke-width="2"/>
    <path d="M138 164Q145 159 152 164Q145 175 138 164" fill="#ff91a3"/>
   </g>
   <path id="smirk" d="M132 155Q138 163 145 153Q152 163 158 155" stroke="#423451" stroke-width="3.1" fill="none"/>
  </g>
  <path d="M128 68L140 84L134 84L145 98L156 84L150 84L162 68Q145 75 128 68" fill="#ffe6d4"/>
  <g transform="translate(145 79)">
   <path d="M0 -14L9 0L0 14L-9 0Z" fill="#a8333a" stroke="#fff8e8" stroke-width="2.6"/>
   <path d="M0 -12L7 0H0L-7 0Z" fill="#ff9f5a"/>
   <path d="M0 -12L-7 0H0Z" fill="#fff0b8"/>
   <path d="M0 0H7L0 12Z" fill="#e5534b"/>
  </g>
  <g id="pin" data-zone="ear" transform="translate(216 81) rotate(17)">
   <circle r="16" fill="#9e2f3c" stroke="#4f232c" stroke-width="3"/>
   <circle r="14" fill="url(#gold)" stroke="#fff7dc" stroke-width="2.6"/>
   <use href="#star" transform="scale(.9)" fill="#c93e3e"/>
   <circle r="3" fill="#fff7d6"/>
  </g>
 </g>
 <g pointer-events="none" id="glints" fill="#fff4a8" stroke="#d08c51" stroke-width="1.3">
  <use href="#star" transform="translate(35 97) scale(1.14)"/><use href="#star" transform="translate(253 79) scale(.68)"/>
  <use href="#star" transform="translate(270 96)"/>
 </g>
 <g id="heart" pointer-events="none">
  <path d="M0 12C-35 -7 -10 -22 0 -10C12 -22 32 -5 0 12Z" fill="#ff829d" stroke="#ffeff5" stroke-width="3"/>
  <path d="M-10 -5L-7 -8" stroke="#fff" stroke-width="3"/>
 </g>
 <g id="doze" pointer-events="none" fill="none" stroke="#7e9bec" stroke-width="4">
  <path d="M0 0H12L0 13H12M19 -22H36L19 -4H36"/>
 </g>
</g></svg>`;

export function mount(container) {
  container.innerHTML = drawing;
  const svg = container.firstElementChild;
  const parts = Object.fromEntries([...svg.querySelectorAll('[id]')].map(el => [el.id, el]));
  function change(key, attr, value) {
    if (parts[key].getAttribute(attr) !== value) parts[key].setAttribute(attr, value);
  }
  const n = x => x.toFixed(2);
  const pivot = (key, x, y, angle, sx=1, sy=1, dx=0, dy=0) =>
    change(key, 'transform', `translate(${n(x+dx)} ${n(y+dy)}) rotate(${n(angle)}) scale(${n(sx)} ${n(sy)}) translate(${-x} ${-y})`);
  const show = (id, opacity) => change(id, 'opacity', n(Math.max(0,Math.min(1,opacity))));
  return {
    draw(p) {
      const t = p.reduced ? 0 : p.time;
      const h = p.height;
      pivot('root',145,276,0,1+p.squash*.035,1-p.squash*.05,0,-h);
      pivot('shadow',155,282,0,1-h*.008,1-h*.01);
      show('shadow',1-h*.017);
      pivot('torso',145,273,0,1+p.sleep*.07,1-p.bob*.008);
      pivot('head',145,175,p.tilt,1,1,p.lookX*2,p.bob);
      pivot('earL',82,86,p.earL);
      pivot('earR',208,86,p.earR);
      pivot('tail',192,249,p.tail);
      pivot('scarf',117,202,p.scarf);
      pivot('charm',145,201,p.scarf*.75);
      pivot('armL',117,209,10+103*p.wave+18*p.lift,1,1,-11*p.wave,-1*p.wave);
      pivot('armR',173,209,-10-16*p.lift);
      pivot('footL',108,252,-p.lift*21,1,1,0,p.lift*8);
      pivot('footR',184,252,p.lift*21,1,1,0,p.lift*8);
      pivot('face',145,135,0,1,1,p.lookX*3,p.lookY*2);
      for(const [side,x,k] of [['L',103,1],['R',187,-1]]) {
        pivot('eye'+side,x,133,0,1,1,p.lookX*2,p.lookY*2);
        pivot('brow'+side,x,105,-k*p.sad*26,1,1,0,-p.sad*4);
        change('lid'+side,'d',`M${x-13} 135q13 ${n(11-28*p.smile)} 26 0`);
      }
      pivot('eyes',145,134,0,1,Math.max(.02,1-p.shut));
      show('eyes', (1-p.shut)*3);
      show('lids',(p.shut-.53)*3);
      show('cheeks',.62+p.blush*.42+p.smile*.25);
      pivot('mouth',145,156,0,1,Math.max(.01,p.mouth));
      show('mouth',p.mouth*4);
      change('smirk','d',p.sad>.4?'M138 161Q145 154 152 161':'M132 155Q138 163 145 153Q152 163 158 155');
      show('heart',p.blush);
      change('heart','transform',`translate(257 ${n(64+4*Math.sin(t*5))}) rotate(15)`);
      show('glints',p.busy ? .7+.3*Math.sin(t*5) : p.smile-p.blush);
      change('doze','transform',`translate(243 ${n(67+4*Math.sin(t*2))}) rotate(-12)`);
      show('doze',p.sleep);
    },
    hit(element) { return element?.closest('[data-zone]')?.dataset.zone ?? null; },
    destroy() { svg.remove(); },
  };
}
