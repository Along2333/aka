// Velocity tilts the body opposite the pull. Reduced motion keeps the static pose.
export function suspendedPose(vx, vy, seconds, reduced) {
  const lean = -Math.tanh(vx / 820);
  const rise = -Math.tanh(vy / 1050);
  const swing = reduced ? 0 : Math.sin(seconds * 8);
  const balance = 0.2 * swing - lean * 0.24;
  const shoulder = 0.68 + 0.22 * rise;
  const roll = lean * 9 + (reduced ? 0 : 1.6 * Math.sin(seconds * 5));
  return {
    ParamBouquet: 0,
    ParamArmL: Math.min(1, shoulder + balance),
    ParamArmR: Math.min(1, shoulder - balance),
    ParamLegWalk: swing * 0.5 - lean * 0.46,
    ParamBodyAngleZ: clamp(roll, -10, 10),
    ParamAngleZ: 2 * roll + 5 * lean,
    ParamAngleY: 12 * rise - 8,
    ParamMouthOpenY: 0.18 + 0.35 * Math.abs(lean),
    ParamBrowLY: 0.35, ParamBrowRY: 0.35,
  };
}

const CUES = {
  blush: 'shy',
  joy: 'happy',
  curious: 'thinking',
  calm: 'gentle',
  sad: 'sad',
  wave: 'wave',
  hop: 'hop',
  twirl: 'dance',
};

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const lerp = (a, b, t) => a + (b - a) * t;
const smoothstep = x => {
  const c = clamp(x, 0, 1);
  return c * c * (3 - 2 * c);
};
const pulse = k => smoothstep(k / 0.22) * smoothstep((1 - k) / 0.28);
const beat = (p, center, width) => Math.cos((Math.PI / 2) * clamp((p - center) / width, -1, 1)) ** 2;

// Original Aka bed SVG assets (aligned to 268x246 overlay coordinate space)
const BED_BACK_SVG = `
  <g transform="translate(8 -18)">
    <ellipse cx="130" cy="251" rx="106" ry="5" fill="#384568" opacity=".16"/>
    <path d="M18 228V165Q18 147 34 147Q48 147 54 161L62 222Z" fill="#859acf" stroke="#435a90" stroke-width="2.8"/>
    <path d="M23 221V166Q23 153 34 153Q43 153 49 164" fill="none" stroke="#c4d6ee" stroke-width="2"/>
    <path d="M34 160l1.6 3.2 3.5.5-2.6 2.5.6 3.5-3.1-1.7-3.1 1.7.6-3.5-2.6-2.5 3.5-.5z" fill="#fae5aa"/>
    <path d="M25 192L216 190Q230 190 236 201L243 211H17Z" fill="#dae8f9" stroke="#57719e" stroke-width="2.3" stroke-linejoin="round"/>
    <path d="M34 192Q28 187 35 178Q41 173 47 174L98 175Q109 175 115 183Q118 189 111 194Q69 200 34 192Z" fill="#f9f8fb" stroke="#a5b9d6" stroke-width="2"/>
    <path d="M43 178Q70 175 103 180" stroke="#fff" stroke-width="2.5" stroke-linecap="round" fill="none"/>
  </g>
`;

const BED_FRONT_QUILT_SVG = `
  <g transform="translate(8 -18)">
    <path d="M136 178Q143 166 164 167Q196 170 229 172Q238 173 241 187L242 211Q229 223 199 222Q165 225 138 216Q131 212 133 204Z"
      fill="#9aaddb" stroke="#5371ab" stroke-width="2.2"/>
    <path d="M139 181Q160 170 183 174L227 178Q233 180 235 187Q207 182 193 184Q159 179 137 191Z" fill="#cddcf3"/>
    <path d="M160 177l-8 39m30-38-3 42m27-39 3 38m-68-20q34-6 54 0t39-1" fill="none" stroke="#8299cc" stroke-width="1.4" opacity=".8"/>
    <path d="M166 204l4-5 5 4-4 5zm37-10 4-5 5 4-4 5z" fill="#f4e5ba"/>
    <path d="M18 224h12v27q0 3-3 3h-5q-4 0-4-4zm208 0h12v26q0 4-4 4h-5q-3 0-3-3z"
      fill="#596fa9" stroke="#425787" stroke-width="2.6"/>
    <path d="M16 207Q16 203 23 203H237Q243 203 243 209V226Q243 232 237 232H23Q16 232 16 226Z"
      fill="#768cc4" stroke="#425787" stroke-width="2.8"/>
    <path d="M20 205H239V217Q160 223 93 218Q48 216 20 220Z" fill="#e7effb"/>
    <path d="M23 225Q82 224 127 227Q188 231 236 224" fill="none" stroke="#afc1e4" stroke-width="1.8" stroke-linecap="round"/>
  </g>
`;

function notebookSvg(x, y, angle, opacity, page = 1, turn = 0) {
  return `<g class="aka-notebook" transform="translate(${x.toFixed(1)} ${y.toFixed(1)}) rotate(${angle.toFixed(1)}) scale(1.12)" opacity="${opacity.toFixed(2)}">
    <path d="M-19-9Q-8-13 0-7Q8-13 19-9V8Q9 6 0 11Q-9 6-19 8Z" fill="#7193b4" stroke="#445b7b" stroke-width="1.4" stroke-linejoin="round"/>
    <g transform="scale(${(0.21 + 0.79 * page).toFixed(2)} 1)">
      <path d="M-17-10Q-8-14 0-8Q8-14 17-10V5Q8 3 0 9Q-8 3-17 5Z" fill="#fff8e8" stroke="#ab9d8e" stroke-width=".8"/>
      <path d="M0-8V9M-13-6q5-1 9 1m-9 2q5-1 9 1m8-3q4-2 9-1m-9 4q4-2 9-1" fill="none" stroke="#c4b9a5" stroke-width=".65"/>
    </g>
    <path d="M0-8Q${(5 + turn * 9).toFixed(1)} ${(-12 - turn * 8).toFixed(1)} ${(turn * 10).toFixed(1)} ${(-8 - turn * 5).toFixed(1)}L${(turn * 12).toFixed(1)} ${(5 - turn * 9).toFixed(1)}Q5 4 0 9Z" fill="#fffdf4" stroke="#c4b9a5" stroke-width=".65" opacity="${turn.toFixed(2)}"/>
  </g>`;
}

// Per-action props, emotion marks, and stage kinematics to make all 77 /act items visually unmistakable.
const ACTION_CHOREOGRAPHY = {
  // Prop-driven actions (matching figure.js + activity.js)
  'fan': { prop: 'fan', fanMode: 'wave', stage: (p, e) => ({ rot: Math.sin(p * Math.PI * 4) * 3.5 * e }) },
  'shy-fan': { prop: 'fan', fanMode: 'cover', stage: (p, e) => ({ tx: -4 * e, rot: -4 * e }) },
  'pout-stern': { prop: 'fan', fanMode: 'tap', mark: 'anger', stage: (p, e) => ({ rot: -3.5 * e }) },
  'soft-sigh': { prop: 'fan', fanMode: 'sigh', stage: (p, e) => ({ ty: 3.5 * e, rot: 3 * e }) },
  'tea': { prop: 'tea', stage: (p, e) => ({ ty: 4 * e }) },
  'sip-tea': { prop: 'teacup', stage: (p, e) => ({ ty: 10 * e, rot: 2.5 * beat(p, 0.57, 0.30) }) },
  'take-photo': { prop: 'camera', stage: (p, e) => ({ ty: -3 * e, rot: -3 * e }) },
  'jot-note': { prop: 'notebook', nbMode: 'write', stage: (p, e) => ({ ty: 3 * e, rot: 2.5 * e }) },
  'ponder': { prop: 'notebook', nbMode: 'ponder', mark: 'think', stage: (p, e) => ({ rot: 4 * e }) },
  'browse-read': { prop: 'notebook', nbMode: 'read', stage: (p, e) => ({ ty: 3 * e }) },
  'music-sway': { prop: 'activity', actProp: 'headphones', actArm: 'listen_sway', mark: 'notes', stage: (p) => ({ tx: Math.sin(p * Math.PI * 2) * 5, rot: Math.sin(p * Math.PI * 2) * 5.5 }) },
  'scroll-phone': { prop: 'activity', actProp: 'phone', actArm: 'hold_phone_swipe', stage: (p) => ({ ty: 3 + Math.sin(p * Math.PI * 2) * 1.2 }) },
  'browse-forum': { prop: 'activity', actProp: 'tablet', actArm: 'hold_tablet_browse', stage: (p) => ({ ty: 4, rot: Math.sin(p * Math.PI * 2) * 2.5 }) },
  'watch-video': { prop: 'activity', actProp: 'tablet', actArm: 'hold_tablet_watch', stage: (p) => ({ ty: 4, rot: Math.sin(p * Math.PI * 2) * 2 }) },
  'type-comment': { prop: 'activity', actProp: 'keyboard', actArm: 'type_keyboard', stage: (p) => ({ ty: 3, tx: Math.sin(p * Math.PI * 10) * 1.2 }) },
  'write-diary': { prop: 'activity', actProp: 'diary', actArm: 'write_diary', stage: (p) => ({ ty: 4, rot: 2.5 }) },
  'scan-pay': { prop: 'activity', actProp: 'phone', actArm: 'hold_phone_scan', stage: (p, e) => ({ tx: 5 * e, ty: -3 * e, rot: 4 * e }) },
  'frost': { prop: 'frost', stage: (p, e) => ({ ty: -7 * e, rot: -4 * e }) },

  // Distinct emotion marks + body kinematics
  'happy': { mark: 'sparkle', stage: (p, e) => ({ ty: -8 * Math.abs(Math.sin(p * Math.PI * 2)) * e, rot: Math.sin(p * Math.PI * 2) * 4 * e }) },
  'gentle': { mark: 'sparkle', stage: (p, e) => ({ rot: 3.5 * e }) },
  'wink': { mark: 'sparkle', stage: (p, e) => ({ rot: -5 * e, ty: -3 * e }) },
  'love': { mark: 'hearts', stage: (p, e) => ({ rot: Math.sin(p * Math.PI * 2) * 5 * e, ty: -4 * e }) },
  'shy': { stage: (p, e) => ({ tx: -6 * e, ty: 3 * e, rot: -4.5 * e }) },
  'surprised': { mark: 'bang', stage: (p, e) => ({ ty: -14 * beat(p, 0.24, 0.18), sx: 1 - 0.04 * beat(p, 0.24, 0.18), sy: 1 + 0.05 * beat(p, 0.24, 0.18) }) },
  'angry': { mark: 'anger', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 10) * 2.5 * e, ty: -2 * e }) },
  'sad': { mark: 'tears', stage: (p, e) => ({ ty: 7 * e, rot: 3 * e }) },
  'sleepy': { mark: 'zzz', stage: (p, e) => ({ ty: 5 * e, rot: 6 * Math.sin(p * Math.PI * 2) * e }) },
  'thinking': { mark: 'think', stage: (p, e) => ({ rot: 5 * e }) },
  'focus': { stage: (p, e) => ({ tx: 4 * e, ty: 2 * e, rot: 3 * e }) },
  'smug': { mark: 'sparkle', stage: (p, e) => ({ ty: -4 * e, rot: -5 * e }) },
  'pout': { stage: (p, e) => ({ tx: -5 * e, rot: -5 * e }) },
  'worried': { mark: 'sweat', stage: (p, e) => ({ ty: 4 * e, rot: Math.sin(p * Math.PI * 3) * 3 * e }) },
  'determined': { stage: (p, e) => ({ ty: -4 * e, sx: 1.03 * e + (1 - e), sy: 1.03 * e + (1 - e) }) },
  'flustered': { mark: 'sweat', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 8) * 5 * e, rot: Math.sin(p * Math.PI * 8) * 5 * e }) },
  'scared': { mark: 'sweat', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 18) * 3.5 * e, ty: 6 * e }) },
  'excited': { mark: 'sparkle', stage: (p, e) => ({ ty: -14 * Math.abs(Math.sin(p * Math.PI * 3)) * e, rot: Math.sin(p * Math.PI * 3) * 4 * e }) },
  'cry': { mark: 'tears', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 14) * 2 * e, ty: 8 * e }) },
  'confused': { mark: 'question', stage: (p, e) => ({ rot: 8 * e }) },

  // Core body motions with strong physical silhouettes
  'jump': { stage: (p) => {
    const crouch = beat(p, 0.14, 0.14);
    const air = p > 0.2 && p < 0.8 ? Math.sin(((p - 0.2) / 0.6) * Math.PI) : 0;
    const land = beat(p, 0.86, 0.14);
    return {
      ty: crouch * 8 - air * 40 + land * 6,
      sx: 1 + (crouch + land) * 0.08 - air * 0.05,
      sy: 1 - (crouch + land) * 0.08 + air * 0.06,
    };
  }},
  'hop': { stage: (p) => {
    const h1 = p < 0.5 ? Math.sin((p / 0.5) * Math.PI) : 0;
    const h2 = p >= 0.5 ? Math.sin(((p - 0.5) / 0.5) * Math.PI) : 0;
    return { ty: -(h1 + h2) * 22, rot: (h1 - h2) * 6 };
  }},
  'spin': { mark: 'sparkle', stage: (p) => {
    const a = p * Math.PI * 2;
    const c = Math.cos(a);
    const s = Math.abs(c) < 0.14 ? (c >= 0 ? 0.14 : -0.14) : c;
    return { sx: s, ty: -Math.sin(p * Math.PI) * 14 };
  }},
  'turn': { stage: (p, e) => ({ sx: 1 - 0.18 * e, tx: 6 * e, rot: -4 * e }) },
  'look': { stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 2) * 7 * e, rot: Math.sin(p * Math.PI * 2) * 4 * e }) },
  'nod': { stage: (p) => ({ ty: Math.max(0, Math.sin(p * Math.PI * 4)) * 5 }) },
  'shake': { stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 6) * 4 * e }) },
  'sit': { stage: (p, e) => ({ ty: 16 * e, sy: 1 - 0.05 * e, sx: 1 + 0.04 * e }) },
  'dizzy': { mark: 'spiral', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 4) * 8 * e, rot: Math.sin(p * Math.PI * 4) * 11 * e }) },
  'walk': { stage: (p) => ({ ty: -Math.abs(Math.sin(p * Math.PI * 2)) * 5, rot: Math.sin(p * Math.PI * 2) * 3.5 }) },
  'run': { stage: (p) => ({ ty: -Math.abs(Math.sin(p * Math.PI * 2)) * 9, rot: 7 + Math.sin(p * Math.PI * 2) * 5 }) },
  'wave': { mark: 'sparkle', stage: (p, e) => ({ rot: -5 * e, ty: -3 * e }) },
  'bow': { stage: (p, e) => ({ ty: 10 * e, rot: 11 * e, sy: 1 - 0.06 * e }) },
  'shiver': { mark: 'sweat', stage: (p, e) => ({ tx: Math.sin(p * Math.PI * 24) * 4.5 * e, ty: 3 * e }) },
  'flap': { stage: (p, e) => ({ ty: -10 * Math.abs(Math.sin(p * Math.PI * 4)) * e }) },
  'dance': { mark: 'notes', stage: (p) => ({ tx: Math.sin(p * Math.PI * 2) * 10, ty: -Math.abs(Math.sin(p * Math.PI * 4)) * 9, rot: Math.sin(p * Math.PI * 2) * 8 }) },
  'peek': { stage: (p, e) => ({ tx: 14 * e, rot: 9 * e }) },

  // Expressive gestures
  'hand-to-chest': { stage: (p, e) => ({ ty: 2 * e, rot: 3 * e }) },
  'reach-out': { stage: (p, e) => ({ tx: 6 * e, ty: -4 * e, rot: 5 * e }) },
  'cover-mouth': { stage: (p, e) => ({ tx: -3 * e, rot: 4 * e }) },
  'hands-to-cheeks': { mark: 'hearts', stage: (p, e) => ({ rot: Math.sin(p * Math.PI * 2) * 6 * e, ty: -3 * e }) },
  'palm-out': { stage: (p, e) => ({ tx: 5 * e, rot: -4 * e }) },
  'fold-arms': { stage: (p, e) => ({ ty: 2 * e, rot: -4 * e }) },
  'hands-on-hips': { stage: (p, e) => ({ ty: -4 * e, rot: -5 * e, sx: 1.03 * e + (1 - e) }) },
  'shrug': { stage: (p, e) => ({ ty: -6 * e, rot: 6 * e }) },
  'lower-head': { stage: (p, e) => ({ ty: 8 * e, rot: 5 * e }) },
  'look-away': { stage: (p, e) => ({ tx: -7 * e, rot: -5 * e }) },
  'sigh': { stage: (p) => ({ ty: -3 * beat(p, 0.25, 0.22) + 8 * beat(p, 0.65, 0.35), rot: 4 * beat(p, 0.65, 0.35) }) },
  'peek-screen': { stage: (p, e) => ({ tx: 10 * e, ty: 3 * e, rot: 7 * e }) },
  'gentle-tap': { stage: (p, e) => ({ tx: 4 * e, ty: -2 * beat(p, 0.45, 0.12) - 2 * beat(p, 0.68, 0.12) }) },
  'curtsy': { stage: (p, e) => ({ ty: 13 * e, rot: 7 * e, sy: 1 - 0.07 * e, sx: 1 + 0.04 * e }) },
  'gentle-cheer': { mark: 'sparkle', stage: (p, e) => ({ ty: -9 * (beat(p, 0.42, 0.14) + beat(p, 0.66, 0.14)), rot: Math.sin(p * Math.PI * 3) * 4 * e }) },
  'worried-soft': { stage: (p, e) => ({ ty: 5 * e, rot: 4 * e }) },
  'gentle-startle': { stage: (p) => ({ ty: -10 * beat(p, 0.26, 0.16), rot: -4 * beat(p, 0.26, 0.16) }) },
  'bright-expect': { mark: 'sparkle', stage: (p, e) => ({ ty: -6 * e, rot: Math.sin(p * Math.PI * 2) * 4 * e }) },
  'gentle-wave': { stage: (p, e) => ({ rot: -4 * e }) },
};

function evalSegmentCurve(segments, time) {
  if (!segments || segments.length < 2) return 0;
  if (time <= segments[0]) return segments[1];
  let t0 = segments[0], v0 = segments[1];
  let i = 2;
  while (i < segments.length) {
    const type = segments[i++];
    if (type === 0) {
      const t1 = segments[i++], v1 = segments[i++];
      if (time <= t1) {
        const u = t1 > t0 ? (time - t0) / (t1 - t0) : 1;
        return lerp(v0, v1, u);
      }
      t0 = t1; v0 = v1;
    } else if (type === 1) {
      const cx1 = segments[i++], cy1 = segments[i++];
      const cx2 = segments[i++], cy2 = segments[i++];
      const t1 = segments[i++], v1 = segments[i++];
      if (time <= t1) {
        const u = t1 > t0 ? (time - t0) / (t1 - t0) : 1;
        const r = 1 - u;
        return r * r * r * v0 + 3 * r * r * u * cy1 + 3 * r * u * u * cy2 + u * u * u * v1;
      }
      t0 = t1; v0 = v1;
    } else if (type === 2 || type === 3) {
      const t1 = segments[i++], v1 = segments[i++];
      if (time <= t1) return type === 2 ? v0 : v1;
      t0 = t1; v0 = v1;
    } else {
      break;
    }
  }
  return v0;
}

function loadImage(url) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`Failed to load texture: ${url}`));
    img.src = url;
  });
}

function createGLRenderer(canvas, atlasImg, rigMeta, rigBin) {
  const gl = canvas.getContext('webgl', {
    alpha: true,
    premultipliedAlpha: true,
    antialias: true,
    stencil: true,
    preserveDrawingBuffer: false,
  });
  if (!gl) throw new Error('WebGL unavailable');

  const vsSrc = `
    attribute vec2 aPos;
    attribute vec2 aUv;
    uniform vec2 uCanvas;
    uniform float uFlipX;
    varying vec2 vUv;
    void main() {
      float nx = (aPos.x / uCanvas.x) * 2.0 - 1.0;
      float ny = 1.0 - (aPos.y / uCanvas.y) * 2.0;
      gl_Position = vec4(nx * uFlipX, ny, 0.0, 1.0);
      vUv = vec2(aUv.x, 1.0 - aUv.y);
    }
  `;
  const fsSrc = `
    precision mediump float;
    uniform sampler2D uTex;
    uniform float uOpacity;
    varying vec2 vUv;
    void main() {
      vec4 c = texture2D(uTex, vUv);
      float a = c.a * uOpacity;
      if (a <= 0.002) discard;
      gl_FragColor = vec4(c.rgb * a, a);
    }
  `;

  function compile(type, src) {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      throw new Error(gl.getShaderInfoLog(sh) || 'Shader compile failed');
    }
    return sh;
  }

  const prog = gl.createProgram();
  gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
  gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    throw new Error(gl.getProgramInfoLog(prog) || 'Program link failed');
  }
  gl.useProgram(prog);

  const aPos = gl.getAttribLocation(prog, 'aPos');
  const aUv = gl.getAttribLocation(prog, 'aUv');
  const uCanvas = gl.getUniformLocation(prog, 'uCanvas');
  const uFlipX = gl.getUniformLocation(prog, 'uFlipX');
  const uOpacity = gl.getUniformLocation(prog, 'uOpacity');
  const uTex = gl.getUniformLocation(prog, 'uTex');

  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, atlasImg);
  gl.generateMipmap(gl.TEXTURE_2D);

  const sorted = [...rigMeta.drawables].sort((a, b) => a.order - b.order);
  const drawables = sorted.map(d => {
    const keyCount = d.axes.reduce((n, ax) => n * ax.keys.length, 1);
    const uvs = new Float32Array(rigBin, d.uvOff, d.vCount * 2);
    const indices = new Uint16Array(rigBin, d.ixOff, d.iCount);
    const keyPos = new Float32Array(rigBin, d.posOff, keyCount * d.vCount * 2);
    const keyOp = new Float32Array(rigBin, d.opOff, keyCount);
    const workPos = new Float32Array(d.vCount * 2);

    const uvBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf);
    gl.bufferData(gl.ARRAY_BUFFER, uvs, gl.STATIC_DRAW);

    const ixBuf = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ixBuf);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);

    const posBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
    gl.bufferData(gl.ARRAY_BUFFER, workPos.byteLength, gl.DYNAMIC_DRAW);

    const strides = [];
    let stride = 1;
    for (const ax of d.axes) {
      strides.push(stride);
      stride *= ax.keys.length;
    }

    return {
      id: d.id,
      vCount: d.vCount,
      iCount: d.iCount,
      axes: d.axes,
      strides,
      keyPos,
      keyOp,
      workPos,
      uvBuf,
      ixBuf,
      posBuf,
    };
  });

  const [cw, ch] = rigMeta.canvas;
  gl.viewport(0, 0, canvas.width, canvas.height);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  gl.uniform2f(uCanvas, cw, ch);
  gl.uniform1i(uTex, 0);

  function evalDrawable(d, params) {
    let corners = [{ idx: 0, w: 1 }];
    for (let ai = 0; ai < d.axes.length; ai++) {
      const ax = d.axes[ai];
      const keys = ax.keys;
      const val = clamp(params[ax.id] ?? 0, keys[0], keys[keys.length - 1]);
      let hi = 1;
      while (hi < keys.length - 1 && keys[hi] < val) hi++;
      const lo = hi - 1;
      const span = keys[hi] - keys[lo];
      const t = span > 1e-6 ? (val - keys[lo]) / span : 0;
      const stride = d.strides[ai];
      const next = [];
      for (const c of corners) {
        if (1 - t > 1e-5) next.push({ idx: c.idx + lo * stride, w: c.w * (1 - t) });
        if (t > 1e-5) next.push({ idx: c.idx + hi * stride, w: c.w * t });
      }
      corners = next;
    }

    let opacity = 0;
    for (const c of corners) opacity += c.w * d.keyOp[c.idx];
    if (opacity <= 0.004) return 0;

    const wp = d.workPos;
    const kp = d.keyPos;
    const len = d.vCount * 2;
    wp.fill(0);
    for (const c of corners) {
      const base = c.idx * len;
      const w = c.w;
      for (let i = 0; i < len; i++) wp[i] += kp[base + i] * w;
    }
    return clamp(opacity, 0, 1);
  }

  return {
    render(params, flipX = 1) {
      gl.clearColor(0, 0, 0, 0);
      gl.clearStencil(0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
      gl.useProgram(prog);
      gl.uniform1f(uFlipX, flipX);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);

      for (const d of drawables) {
        const opacity = evalDrawable(d, params);
        if (opacity <= 0.004) continue;

        // Clip iris cleanly inside eye-white aperture using WebGL stencil buffer
        const isWhiteL = d.id === 'f_whiteL', isWhiteR = d.id === 'f_whiteR';
        const isIrisL = d.id === 'f_irisL', isIrisR = d.id === 'f_irisR';
        if (isWhiteL || isWhiteR) {
          gl.enable(gl.STENCIL_TEST);
          gl.stencilMask(0xff);
          gl.stencilFunc(gl.ALWAYS, isWhiteL ? 1 : 2, 0xff);
          gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        } else if (isIrisL || isIrisR) {
          gl.enable(gl.STENCIL_TEST);
          gl.stencilMask(0x00);
          gl.stencilFunc(gl.EQUAL, isIrisL ? 1 : 2, 0xff);
          gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        } else {
          gl.disable(gl.STENCIL_TEST);
        }

        gl.uniform1f(uOpacity, opacity);

        gl.bindBuffer(gl.ARRAY_BUFFER, d.posBuf);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, d.workPos);
        gl.enableVertexAttribArray(aPos);
        gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0);

        gl.bindBuffer(gl.ARRAY_BUFFER, d.uvBuf);
        gl.enableVertexAttribArray(aUv);
        gl.vertexAttribPointer(aUv, 2, gl.FLOAT, false, 0, 0);

        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, d.ixBuf);
        gl.drawElements(gl.TRIANGLES, d.iCount, gl.UNSIGNED_SHORT, 0);
      }
      gl.disable(gl.STENCIL_TEST);
    },
    destroy() {
      for (const d of drawables) {
        gl.deleteBuffer(d.uvBuf);
        gl.deleteBuffer(d.ixBuf);
        gl.deleteBuffer(d.posBuf);
      }
      gl.deleteTexture(tex);
      gl.deleteProgram(prog);
    },
  };
}

export function buildVocabulary(model3, vocabEntries) {
  const supported = new Set(Object.keys(model3.FileReferences.Motions || {}));
  const map = new Map();
  for (const id of supported) map.set(id, id);
  for (const entry of vocabEntries || []) {
    if (!supported.has(entry.id)) continue;
    map.set(entry.id, entry.id);
    for (const alias of entry.names?.zh ?? []) map.set(alias, entry.id);
    for (const alias of entry.names?.en ?? []) map.set(alias.toLowerCase(), entry.id);
  }
  return map;
}

// Compute overlay anchor positions (in 268x246 SVG space) from current Live2D parameters
function computeAnchors(cur, flipX) {
  const cx = 134;
  const mapX = x => (flipX < 0 ? cx * 2 - x : x);
  const aL = cur.ParamArmL ?? 0;
  const aR = cur.ParamArmR ?? 0;
  const bodyZ = cur.ParamBodyAngleZ ?? 0;
  const headX = cur.ParamAngleX ?? 0;
  const headY = cur.ParamAngleY ?? 0;
  const headZ = cur.ParamAngleZ ?? 0;
  const breath = cur.ParamBreath ?? 0;

  const bodyShiftX = bodyZ * 0.45;
  const bodyShiftY = -breath * 1.4;

  // Near hand (screen left in default facing) & Far hand (screen right)
  const nearRawX = 95 + bodyShiftX - (aL > 0 ? aL * 16 : aL * 24);
  const nearRawY = 176 + bodyShiftY - (aL > 0 ? aL * 38 : -aL * 20);
  const farRawX = 173 + bodyShiftX + (aR > 0 ? aR * 16 : aR * 24);
  const farRawY = 176 + bodyShiftY - (aR > 0 ? aR * 38 : -aR * 20);

  const headCx = 134 + bodyShiftX + headX * 0.28;
  const headCy = 95 + bodyShiftY - headY * 0.22;
  const rad = (headZ * Math.PI) / 180;
  const cos = Math.cos(rad), sin = Math.sin(rad);
  const rotHead = (dx, dy) => [
    mapX(headCx + dx * cos - dy * sin),
    headCy + dx * sin + dy * cos,
  ];

  return {
    near: [mapX(nearRawX), nearRawY],
    far: [mapX(farRawX), farRawY],
    earL: rotHead(-56, 2),
    earR: rotHead(56, 2),
    mark: rotHead(64, -46),
    head: [mapX(headCx), headCy],
  };
}

function renderMark(kind, [mx, my], t, opacity) {
  if (!kind || opacity <= 0.02) return '';
  const op = opacity.toFixed(2);
  switch (kind) {
    case 'think': {
      let s = '';
      for (let i = 0; i < 3; i++) {
        const y = my - i * 8 - Math.sin(t * 3.2 + i) * 2;
        s += `<circle cx="${(mx + i * 7).toFixed(1)}" cy="${y.toFixed(1)}" r="${2.2 + i * 1.1}" fill="#e6f4ff" stroke="#6ba8e5" stroke-width="1.1" opacity="${op}"/>`;
      }
      return s;
    }
    case 'question':
      return `<text x="${mx.toFixed(1)}" y="${(my + 4 - Math.sin(t * 5) * 2).toFixed(1)}" font-size="24" font-weight="700" fill="#5b88b8" stroke="#ffffff" stroke-width="2.2" paint-order="stroke" opacity="${op}">?</text>`;
    case 'bang':
      return `<text x="${mx.toFixed(1)}" y="${(my + 4 - Math.sin(t * 8) * 2.5).toFixed(1)}" font-size="24" font-weight="800" fill="#e06f8b" stroke="#ffffff" stroke-width="2.2" paint-order="stroke" opacity="${op}">!</text>`;
    case 'sweat': {
      const drop = (t * 14) % 9;
      return `<path d="M${mx.toFixed(1)} ${(my - 8 + drop).toFixed(1)}q-7 13 0 13q7 0 0 -13" fill="#9ed4ff" stroke="#5a8ec4" stroke-width="1.1" opacity="${op}"/>`;
    }
    case 'anger': {
      const s = 1 + Math.sin(t * 12) * 0.08;
      return `<g transform="translate(${mx.toFixed(1)} ${my.toFixed(1)}) scale(${s.toFixed(2)})" stroke="#de6f8c" stroke-width="2.4" stroke-linecap="round" fill="none" opacity="${op}">
        <path d="M-7 -2q6 0 6 -6M3 -8q0 6 6 6M3 8q0 -6 6 -6M-7 2q6 0 6 6"/>
      </g>`;
    }
    case 'hearts': {
      let s = '';
      for (let i = 0; i < 3; i++) {
        const phase = (t * 0.85 + i * 0.33) % 1;
        const hx = mx - 18 + i * 16 + Math.sin(phase * Math.PI * 2 + i) * 5;
        const hy = my + 18 - phase * 34;
        const a = Math.sin(phase * Math.PI) * opacity;
        const sc = 0.55 + (i % 2) * 0.25;
        s += `<path d="M0 5 C-8 -1 -5 -9 0 -4 C5 -9 8 -1 0 5Z" transform="translate(${hx.toFixed(1)} ${hy.toFixed(1)}) scale(${sc})" fill="#f285ab" stroke="#ffffff" stroke-width="0.9" opacity="${a.toFixed(2)}"/>`;
      }
      return s;
    }
    case 'tears': {
      let s = '';
      for (let i = 0; i < 2; i++) {
        const phase = (t * 1.4 + i * 0.5) % 1;
        const tx = (i === 0 ? 108 : 160) + (i === 0 ? -1 : 1) * phase * 4;
        const ty = 112 + phase * 22;
        const a = Math.sin(phase * Math.PI) * opacity;
        s += `<path d="M0 -4 Q-4 3 0 5 Q4 3 0 -4Z" transform="translate(${tx.toFixed(1)} ${ty.toFixed(1)})" fill="#8fd0ff" stroke="#4f8cc9" stroke-width="0.8" opacity="${a.toFixed(2)}"/>`;
      }
      return s;
    }
    case 'sparkle': {
      let s = '';
      for (let i = 0; i < 3; i++) {
        const ph = (t * 1.6 + i * 0.35) % 1;
        const sx = mx - 24 + i * 20;
        const sy = my + 10 - i * 11 - ph * 8;
        const sc = (0.5 + 0.5 * Math.sin(ph * Math.PI)) * 0.9;
        s += `<path d="M0-7Q1-1 7 0Q1 1 0 7Q-1 1-7 0Q-1-1 0-7Z" transform="translate(${sx.toFixed(1)} ${sy.toFixed(1)}) scale(${sc.toFixed(2)})" fill="#fff3b0" stroke="#e3b659" stroke-width="0.7" opacity="${(Math.sin(ph * Math.PI) * opacity).toFixed(2)}"/>`;
      }
      return s;
    }
    case 'notes': {
      let s = '';
      for (let i = 0; i < 2; i++) {
        const ph = (t * 0.9 + i * 0.5) % 1;
        const nx = mx - 8 + i * 16 + Math.sin(ph * Math.PI * 2) * 5;
        const ny = my + 12 - ph * 28;
        const a = Math.sin(ph * Math.PI) * opacity;
        s += `<g transform="translate(${nx.toFixed(1)} ${ny.toFixed(1)})" fill="#6ba8e5" opacity="${a.toFixed(2)}">
          <ellipse cx="0" cy="4" rx="3.2" ry="2.2" transform="rotate(-18 0 4)"/>
          <path d="M2.6 3.5V-7L9 -9V-6L3.8 -4.5V3.5Z"/>
        </g>`;
      }
      return s;
    }
    case 'spiral': {
      const rot = (t * 240) % 360;
      return `<g transform="translate(${mx.toFixed(1)} ${my.toFixed(1)}) rotate(${rot.toFixed(1)})" fill="none" stroke="#6c8eac" stroke-width="2" stroke-linecap="round" opacity="${op}">
        <path d="M0 0 C3 -3 7 1 5 5 C2 10 -6 9 -8 3 C-10 -5 -2 -12 6 -10"/>
      </g>`;
    }
    case 'zzz': {
      let s = '';
      for (let i = 0; i < 3; i++) {
        const ph = (t * 0.55 + i * 0.33) % 1;
        const zx = mx - 6 + ph * 20;
        const zy = my + 12 - ph * 34;
        const a = Math.sin(ph * Math.PI) * opacity;
        s += `<text x="${zx.toFixed(1)}" y="${zy.toFixed(1)}" font-size="${(10 + ph * 8).toFixed(1)}" font-weight="700" fill="#6ba8e5" stroke="#ffffff" stroke-width="1.6" paint-order="stroke" opacity="${a.toFixed(2)}">Z</text>`;
      }
      return s;
    }
    default:
      return '';
  }
}

function renderPropsAndFx(choreo, progress, env, anchors, t, asleep, bedOpacity) {
  let fx = '';
  let bedBack = '';

  if (bedOpacity > 0.02) {
    bedBack = `<g opacity="${bedOpacity.toFixed(2)}">${BED_BACK_SVG}</g>`;
    fx += `<g opacity="${bedOpacity.toFixed(2)}">${BED_FRONT_QUILT_SVG}</g>`;
    fx += renderMark('zzz', [194, 86], t, bedOpacity);
    return { bedBack, fx };
  }

  if (!choreo || env <= 0.01) return { bedBack, fx };

  const [nx, ny] = anchors.near;
  const [fxX, fxY] = anchors.far;
  const cx = (nx + fxX) / 2;
  const cy = (ny + fxY) / 2;

  if (choreo.prop === 'fan') {
    const mode = choreo.fanMode || 'wave';
    const tapping = mode === 'tap';
    const cover = mode === 'cover';
    const sigh = mode === 'sigh';
    const twice = beat(progress, 0.43, 0.095) + beat(progress, 0.64, 0.095);
    const fanX = cover ? anchors.head[0] - 8 : nx + 8;
    const fanY = cover ? anchors.head[1] + 40 : ny - 4;
    const fanAngle = tapping
      ? 100 + 28 * twice
      : cover
        ? -12 + Math.sin(progress * Math.PI * 4) * 5
        : sigh
          ? -32 + Math.sin(progress * Math.PI * 2) * 16
          : -22 + Math.sin(progress * 22) * 18;
    const fanShape = tapping
      ? '<path d="M0 2L-3.8-24Q0-29 3.8-24L1.2 2Z" fill="#d8efff" stroke="#6285a8" stroke-width="1.2"/><path d="M0-2L0-24" stroke="#8fb3cf" stroke-width=".9"/>'
      : '<path d="M0 0L-26 -22Q0 -44 26 -22Z" fill="#d8efff" stroke="#6f94b5" stroke-width="1.25"/><path d="M0 0L-14 -31M0 0V-35M0 0L14 -31" stroke="#8fb2cf" stroke-width="1" fill="none"/><path d="M-19 -17Q0 -31 19 -17" stroke="#f6e7be" stroke-width="1.1" fill="none"/>';
    fx += `<g class="aka-fan" transform="translate(${fanX.toFixed(1)} ${fanY.toFixed(1)}) rotate(${fanAngle.toFixed(1)}) scale(${tapping ? 1.0 : cover ? 0.95 : 1.08})" opacity="${env.toFixed(2)}">${fanShape}</g>`;
  } else if (choreo.prop === 'camera') {
    const camX = cx;
    const camY = cy - 10;
    const shutter = beat(progress, 0.58, 0.06);
    fx += `<g class="aka-camera" transform="translate(${camX.toFixed(1)} ${camY.toFixed(1)}) scale(1.1)" opacity="${env.toFixed(2)}">
      <path d="M-14-9v-3q0-2 2-2h9q2 0 3 2l2 3z" fill="#afc5de" stroke="#2d4064" stroke-width="1.5"/>
      <rect x="11" y="-12" width="7" height="4" rx="1.4" fill="#eed393" stroke="#2d4064" stroke-width="1.2"/>
      <rect x="-22" y="-10" width="44" height="25" rx="4.5" fill="#516e99" stroke="#273858" stroke-width="1.7"/>
      <path d="M-20-4v-1a3 3 0 013-3h34a3 3 0 013 3v1z" fill="#d9e9f7"/>
      <rect x="-18" y="-5.5" width="7" height="4.5" rx="1" fill="#f6f1db"/>
      <circle cx="0" cy="3" r="10.6" fill="#c2d7ea" stroke="#273858" stroke-width="1.5"/>
      <circle cx="0" cy="3" r="7.2" fill="#344d74" stroke="#7fa9d1" stroke-width="1.2"/>
      <circle cx="0" cy="3" r="4.8" fill="#24324e"/>
      <path d="M-4.2.9q.8-2.8 3.7-3.1" fill="none" stroke="#a9e1f1" stroke-width="1.35" stroke-linecap="round"/>
      <circle cx="3.2" cy="5.1" r="1.15" fill="#8ab9eb"/>
    </g>`;
    if (shutter > 0.02) {
      fx += `<g class="aka-shutter" transform="translate(${(camX + 18).toFixed(1)} ${(camY - 12).toFixed(1)}) scale(1.4)" opacity="${(shutter * 0.85).toFixed(2)}">
        <circle r="10" fill="#f8f3d9" opacity=".6"/><path d="M0-10Q1-1 9 0Q1 1 0 10Q-1 1-9 0Q-1-1 0-10Z" fill="#fffbea" stroke="#e5d7aa" stroke-width=".7"/>
      </g>`;
    }
  } else if (choreo.prop === 'notebook') {
    const mode = choreo.nbMode || 'read';
    const writing = mode === 'write';
    const ponder = mode === 'ponder';
    const nbX = writing || ponder ? fxX - 18 : cx;
    const nbY = writing || ponder ? fxY - 4 : cy - 4;
    const page = writing ? 1 - beat(progress, 0.91, 0.1) : 1;
    const turn = mode === 'read' ? beat(progress, 0.66, 0.15) : 0;
    fx += notebookSvg(nbX, nbY, writing ? -9 : -3, env, page, turn);
    if (writing) {
      const wobble = Math.sin(progress * Math.PI * 10) * 3;
      fx += `<path class="aka-pen" d="M-5 7L5-8" transform="translate(${(nbX - 6 + wobble).toFixed(1)} ${(nbY - 2).toFixed(1)})" opacity="${env.toFixed(2)}" stroke="#4e698f" stroke-width="2.4" stroke-linecap="round"/>`;
    }
  } else if (choreo.prop === 'teacup' || choreo.prop === 'tea') {
    const sip = choreo.prop === 'teacup' ? beat(progress, 0.57, 0.30) : 0.35 * env;
    const cupX = lerp(cx, anchors.head[0], 0.35 * sip);
    const cupY = lerp(cy - 6, anchors.head[1] + 44, 0.72 * sip);
    const curl = Math.sin(t * 3.5) * 1.4;
    fx += `<g class="aka-teacup" transform="translate(${cupX.toFixed(1)} ${cupY.toFixed(1)}) rotate(${(-18 * sip).toFixed(1)}) scale(1.25)" opacity="${env.toFixed(2)}">
      <path d="M-10-4Q-9 8 0 8Q9 8 10-4Z" fill="#f6f1e6" stroke="#6d89a3" stroke-width="1.25"/>
      <ellipse cy="-4" rx="10" ry="3" fill="#f3e7cb" stroke="#6d89a3" stroke-width="1.1"/>
      <ellipse cy="-3.8" rx="7.5" ry="1.6" fill="#a8ae66"/>
      <path d="M-6 2Q0 5 6 2M-4 7H4" fill="none" stroke="#84a6bc" stroke-width=".95" stroke-linecap="round"/>
      <path d="M-3-9q${(-4 + curl).toFixed(1)}-3 -1-6m7 4q${(3 + curl).toFixed(1)}-3 1-6" fill="none" stroke="#ffffff" stroke-width="1.2" stroke-linecap="round" opacity=".88"/>
    </g>`;
  } else if (choreo.prop === 'frost') {
    for (let i = 0; i < 5; i++) {
      const angle = t * 2.1 + (i * Math.PI * 2) / 5;
      const x = 134 + Math.cos(angle) * 82;
      const y = 136 + Math.sin(angle) * 46;
      const sc = 1.15 + 0.25 * Math.sin(t * 4 + i);
      fx += `<g transform="translate(${x.toFixed(1)} ${y.toFixed(1)}) rotate(${(t * 42 + i * 25).toFixed(1)}) scale(${sc.toFixed(2)})" stroke="#8fd4ff" stroke-width="1.6" stroke-linecap="round" opacity="${env.toFixed(2)}">
        <path d="M-7 0H7M-3.5 -6L3.5 6M-3.5 6L3.5 -6"/>
        <circle r="1.8" fill="#ffffff" stroke="none"/>
      </g>`;
    }
  }

  if (choreo.mark) {
    fx += renderMark(choreo.mark, anchors.mark, t, env);
  }

  return { bedBack, fx };
}

function decodeBase64ToArrayBuffer(b64) {
  const clean = String(b64 || '').replace(/^data:[^;]+;base64,/, '').replace(/\s+/g, '');
  const bin = atob(clean);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes.buffer;
}

export async function loadLive2DFromPayload(payload) {
  const atlasImg = await loadImage(payload.atlasDataUrl);
  const rigBin = decodeBase64ToArrayBuffer(payload.rigBinB64);
  return createLive2DMount({
    model3: payload.model3,
    rigMeta: payload.rigMeta,
    rigBin,
    atlasImg,
  });
}

async function createLive2DMount({ model3, rigMeta, rigBin, atlasImg }) {
  const names = buildVocabulary(model3);
  const motionCache = new Map();

  async function fetchMotion(id) {
    if (motionCache.has(id)) return motionCache.get(id);
    const list = model3.FileReferences.Motions?.[id];
    if (!list?.length) return null;
    const p = fetch(new URL(list[0].File, import.meta.url))
      .then(r => (r.ok ? r.json() : null))
      .catch(() => null);
    motionCache.set(id, p);
    return p;
  }

  const idleMotion = await fetchMotion('Idle');

  return async container => {
    const stage = document.createElement('div');
    stage.className = 'live2d';
    container.append(stage);

    const bodyWrap = document.createElement('div');
    bodyWrap.className = 'live2d-body';
    stage.append(bodyWrap);

    const bedBackSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    bedBackSvg.setAttribute('class', 'live2d-bed-back');
    bedBackSvg.setAttribute('viewBox', '0 0 268 246');
    bodyWrap.append(bedBackSvg);

    const canvas = document.createElement('canvas');
    canvas.width = 656;
    canvas.height = 600;
    bodyWrap.append(canvas);

    const fxSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    fxSvg.setAttribute('class', 'live2d-fx');
    fxSvg.setAttribute('viewBox', '0 0 268 246');
    bodyWrap.append(fxSvg);

    const zonesSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    zonesSvg.setAttribute('class', 'live2d-zones');
    zonesSvg.setAttribute('viewBox', '0 0 100 100');
    zonesSvg.innerHTML = `
      <ellipse data-zone="ear" cx="50" cy="18" rx="36" ry="14" fill="transparent"/>
      <ellipse data-zone="head" cx="50" cy="40" rx="28" ry="20" fill="transparent"/>
      <ellipse data-zone="paw" cx="50" cy="74" rx="26" ry="12" fill="transparent"/>
      <ellipse data-zone="body" cx="50" cy="84" rx="24" ry="13" fill="transparent"/>
      <ellipse data-zone="tail" cx="24" cy="68" rx="14" ry="14" fill="transparent"/>
      <ellipse data-zone="tail" cx="76" cy="68" rx="14" ry="14" fill="transparent"/>
    `;
    stage.append(zonesSvg);

    let glRenderer;
    try {
      glRenderer = createGLRenderer(canvas, atlasImg, rigMeta, rigBin);
    } catch (err) {
      stage.remove();
      throw err;
    }

    const defaults = {};
    for (const p of rigMeta.params) defaults[p.id] = p.def;

    const cur = { ...defaults };

    // Spring physics for hair, skirt, and airborne drag trailing
    const phys = {
      front: { x: 0, v: 0 },
      side: { x: 0, v: 0 },
      back: { x: 0, v: 0 },
      dragTilt: { x: 0, v: 0 },
      dragStretch: { x: 0, v: 0 },
    };
    function stepSpring(s, target, k, damp, dt, lo = -1, hi = 1) {
      s.v += ((target - s.x) * k - s.v * damp) * dt;
      s.x = clamp(s.x + s.v * dt, lo, hi);
      return s.x;
    }

    let lastTime = 0;
    let playId = 0;
    let locoGait = null;
    let locoFacing = -1;
    let ragdollAngle = 0;
    let dragVx = 0;
    let dragVy = 0;
    let bedOpacity = 0;
    let active = null; // { id, data, t, fadeIn, fadeOut, loop, ending, endT }

    let generation=0, sustained=null, observed='unknown';
    function startMotion(id) {
      const seq=++generation;
      fetchMotion(id).then(data => {
        if (!data || seq!==generation) return;
        active = {
          id,
          data,
          t: 0,
          fadeIn: 0.16,
          fadeOut: 0.26,
          loop: sustained===id || Boolean(data.Meta?.Loop),
          ending: false,
          endT: 0,
        };
      });
    }

    function stopActive() {
      generation++;
      if (active && !active.ending) {
        active.ending = true;
        active.endT = 0;
      }
    }

    return {
      get observedPose(){ return observed; },
      supportsPose(name){return ['stand','sleep'].includes(name)||names.has(name);},
      setActivity(name){
        if(name && !names.has(name))return false;
        const next=name ? names.get(name) : null;
        if(sustained===next && next && active?.id===next && !active.ending)return true;
        sustained=next;
        observed='unknown';
        if(next)startMotion(next);else stopActive();
        return true;
      },
      perform(name, sleep) {
        if(sustained)return false;
        const key = names.get(name) ?? names.get(String(name).toLowerCase());
        if (key === 'sleep') {
          sleep(true);
          return true;
        }
        if (!key) return false;
        if (key === 'stand' || key === 'neutral') {
          stopActive();
          if (key === 'stand') startMotion('stand');
          return true;
        }
        startMotion(key);
        return true;
      },
      setLocomotion(gait, facing) {
        if (gait === locoGait && facing === locoFacing) return;
        locoGait = gait;
        if (facing === 1 || facing === -1) locoFacing = facing;
        if (gait) startMotion(gait === 'run' ? 'run' : 'walk');
        else if(sustained) startMotion(sustained); else stopActive();
      },
      setRagdoll(angleDeg) {
        ragdollAngle = Number.isFinite(angleDeg) ? angleDeg : 0;
      },
      setDragVelocity(vx, vy) {
        dragVx = Number.isFinite(vx) ? vx : 0;
        dragVy = Number.isFinite(vy) ? vy : 0;
      },
      draw(pose) {
        const t = pose.time ?? 0;
        const dt = clamp(lastTime ? t - lastTime : 1 / 60, 0.001, 0.06);
        lastTime = t;

        if (pose.playId !== playId) {
          playId = pose.playId;
          const mapped = CUES[pose.action];
          if (mapped && !sustained && !pose.asleep && !pose.held) startMotion(mapped);
        }

        const target = { ...defaults };
        const asleep = Boolean(pose.asleep);
        const speaking = Boolean(pose.speaking);
        const reduced = Boolean(pose.reduced);
        const held = Boolean(pose.held);

        let activeChoreo = null;
        let activeProgress = 0;
        let activeWeight = 0;

        if (asleep) {
          target.ParamBouquet = 1;
          target.ParamEyeLOpen = 0;
          target.ParamEyeROpen = 0;
          target.ParamAngleY = -16;
          target.ParamAngleZ = 10 + (reduced ? 0 : Math.sin(t * 1.4) * 2.5);
          target.ParamBreath = 0.5 + 0.5 * Math.sin(t * 1.8);
          target.ParamMouthOpenY = Math.max(0, 0.08 + 0.06 * Math.sin(t * 1.8));
          if (active) active = null;
        } else {
          if (idleMotion) {
            const dur = idleMotion.Meta?.Duration || 4;
            const it = t % dur;
            for (const c of idleMotion.Curves) {
              if (c.Target === 'Parameter') target[c.Id] = evalSegmentCurve(c.Segments, it);
            }
          } else {
            target.ParamBreath = 0.5 + 0.5 * Math.sin(t * 2.2);
          }

          const gx = clamp(pose.lookX ?? 0, -1, 1);
          const gy = clamp(pose.lookY ?? 0, -1, 1);
          target.ParamAngleX = gx * 18;
          target.ParamAngleY = -gy * 14;
          target.ParamEyeBallX = gx * 0.75;
          target.ParamEyeBallY = -gy * 0.65;

          // Crisp anime blink (every ~3.4s: 0.07s close, 0.06s hold shut, 0.10s open)
          const cycle = (t + 0.8) % 3.4;
          let autoBlink = 0;
          if (!reduced && cycle < 0.23) {
            if (cycle < 0.07) autoBlink = cycle / 0.07;
            else if (cycle < 0.13) autoBlink = 1;
            else autoBlink = Math.max(0, 1 - (cycle - 0.13) / 0.10);
          }
          target.ParamEyeLOpen = clamp(1 - autoBlink, 0, 1);
          target.ParamEyeROpen = clamp(1 - autoBlink, 0, 1);

          if (held) Object.assign(target, suspendedPose(dragVx, dragVy, t, reduced));

          if (speaking) {
            target.ParamBouquet = 0;
            const m = clamp(pose.mouth ?? (0.5 + 0.45 * Math.sin(t * 22)), 0, 1);
            target.ParamMouthOpenY = m;
            target.ParamMouthForm = 0.35;
          }

          if (active && !held) {
            const dur = Math.max(0.1, active.data.Meta?.Duration || 2.0);
            active.t += dt;
            let weight = clamp(active.t / active.fadeIn, 0, 1);
            if (active.ending) {
              active.endT += dt;
              weight *= clamp(1 - active.endT / active.fadeOut, 0, 1);
              if (active.endT >= active.fadeOut) active = null;
            } else if (!active.loop && active.t >= dur) {
              active.ending = true;
              active.endT = 0;
            }
            if (active) {
              const mt = active.loop ? (active.t % dur) : Math.min(active.t, dur);
              activeProgress = clamp(mt / dur, 0, 1);
              activeWeight = weight;
              activeChoreo = ACTION_CHOREOGRAPHY[active.id] ?? null;
              for (const c of active.data.Curves) {
                if (c.Target !== 'Parameter') continue;
                const val = evalSegmentCurve(c.Segments, mt);
                if (speaking && c.Id === 'ParamMouthOpenY') continue;
                target[c.Id] = lerp(target[c.Id] ?? 0, val, weight);
              }
            }
          }
        }

        // Smooth parameter damping
        const rate = 1 - Math.exp(-15 * dt);
        const fastRate = 1 - Math.exp(-46 * dt);
        for (const p of rigMeta.params) {
          const id = p.id;
          const r = (id === 'ParamEyeLOpen' || id === 'ParamEyeROpen' || id === 'ParamMouthOpenY') ? fastRate : rate;
          cur[id] = lerp(cur[id] ?? p.def, target[id] ?? p.def, r);
        }

        // Airborne drag trailing spring (rotates entire body around upper grab pivot opposite drag velocity)
        const targetDragTilt = held
          ? clamp(-dragVx * 0.026, -34, 34) + (reduced ? 0 : Math.sin(t * 6.8) * 2.4)
          : 0;
        const targetDragStretch = held ? clamp(-dragVy * 0.00007, -0.06, 0.07) : 0;
        const dragTilt = stepSpring(phys.dragTilt, targetDragTilt, held ? 48 : 36, held ? 6.4 : 7.5, dt, -38, 38);
        const dragStretch = stepSpring(phys.dragStretch, targetDragStretch, 55, 8.5, dt, -0.08, 0.09);

        // Real-time secondary hair/skirt physics (boosted strongly by drag inertia)
        if (!reduced) {
          const dragWind = held ? clamp(-dragVx / 620, -1.2, 1.2) : 0;
          const headDrive = (cur.ParamAngleZ / 30) * 0.55 + (cur.ParamBodyAngleZ / 10) * 0.45 + dragWind * 0.85;
          const turnDrive = (cur.ParamAngleX / 30) * 0.45 + dragWind * 1.0;
          cur.ParamHairFront = clamp((target.ParamHairFront ?? 0) * 0.45 + stepSpring(phys.front, headDrive, 46, 6.0, dt), -1, 1);
          cur.ParamHairSide = clamp((target.ParamHairSide ?? 0) * 0.45 + stepSpring(phys.side, headDrive + turnDrive * 0.5, 34, 4.8, dt), -1, 1);
          cur.ParamHairBack = clamp((target.ParamHairBack ?? 0) * 0.45 + stepSpring(phys.back, turnDrive + headDrive * 0.55, 28, 4.4, dt), -1, 1);
        }

        // Bed transition for sleep
        observed=held||locoGait?'busy':asleep?'sleep':
          active && !active.ending && activeWeight>0 && active.id===sustained ? active.id :
          !active && !sustained?'stand':'unknown';
        bedOpacity = lerp(bedOpacity, asleep ? 1 : 0, 1 - Math.exp(-10 * dt));

        // Combine stage kinematics (action motion + airborne drag + ragdoll drop + sleep bed lie)
        let tx = 0, ty = 0, rot = 0, sx = 1, sy = 1;
        if (activeChoreo?.stage && !held && !asleep) {
          const env = active?.loop ? activeWeight : pulse(activeProgress) * activeWeight;
          const st = activeChoreo.stage(activeProgress, env) || {};
          tx = (st.tx ?? 0) * activeWeight;
          ty = (st.ty ?? 0) * activeWeight;
          rot = (st.rot ?? 0) * activeWeight;
          sx = lerp(1, st.sx ?? 1, activeWeight);
          sy = lerp(1, st.sy ?? 1, activeWeight);
        }

        const totalRot = rot + dragTilt + ragdollAngle;
        const totalSy = sy * (1 + dragStretch);
        const totalSx = sx * (1 - dragStretch * 0.45);
        bodyWrap.style.transformOrigin = held ? '50% 18%' : '50% 62%';
        bodyWrap.style.transform =
          Math.abs(tx) > 0.1 || Math.abs(ty) > 0.1 || Math.abs(totalRot) > 0.1 || Math.abs(totalSx - 1) > 0.002 || Math.abs(totalSy - 1) > 0.002
            ? `translate(${tx.toFixed(1)}px, ${ty.toFixed(1)}px) rotate(${totalRot.toFixed(1)}deg) scale(${totalSx.toFixed(3)}, ${totalSy.toFixed(3)})`
            : '';

        // Sleep lying transform on canvas so Aka tucks cleanly into the bed between pillow & quilt
        if (bedOpacity > 0.01) {
          const b = bedOpacity;
          canvas.style.transform = `translate(${(-16 * b).toFixed(1)}px, ${(34 * b).toFixed(1)}px) rotate(${(-74 * b).toFixed(1)}deg) scale(${(1 - 0.18 * b).toFixed(3)})`;
        } else if (canvas.style.transform) {
          canvas.style.transform = '';
        }

        // Render props & effects SVG layers
        const flipX = locoFacing === 1 ? -1 : 1;
        const anchors = computeAnchors(cur, flipX);
        const propEnv = active?.loop ? activeWeight : pulse(activeProgress) * activeWeight;
        const { bedBack, fx } = renderPropsAndFx(
          held ? null : activeChoreo,
          activeProgress,
          propEnv,
          anchors,
          t,
          asleep,
          bedOpacity,
        );
        if (bedBackSvg.innerHTML !== bedBack) bedBackSvg.innerHTML = bedBack;
        if (fxSvg.innerHTML !== fx) fxSvg.innerHTML = fx;

        zonesSvg.classList.toggle('resting', asleep);
        glRenderer.render(cur, flipX);
      },
      hit(el) {
        return el?.closest?.('[data-zone]')?.dataset.zone ?? null;
      },
      destroy() {
        glRenderer.destroy();
        stage.remove();
      },
    };
  };
}
