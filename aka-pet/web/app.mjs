import { escapeSpot, readingClock } from './comfort.mjs';
import { poses, dialogueLayer, restingMood } from './continuity.mjs';
import { Motion, reactions } from './motion.mjs';
import { desktopRenderer } from './renderer.mjs';
import { resolveLocale, strings } from './strings.mjs';
import { startDomI18n, translateText } from './i18n.mjs';
import { createInbox, calmDesktop } from './inbox.mjs';
import { speechBeats, beatHoldMs } from './speech.mjs';
import { BUILTIN_STICKERS, getStickers, setStickers, renderStickerFragment, tokenizeTypingUnits } from './stickers.mjs';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = selector => document.querySelector(selector);
const motion = new Motion(matchMedia('(prefers-reduced-motion: reduce)').matches);
const actor = await desktopRenderer($('#actor'));
let uiLang = resolveLocale(navigator.language);
let ui = strings(uiLang);
let domI18n = null;
document.documentElement.lang = uiLang === 'zh' ? 'zh-CN' : uiLang;

function label(button, text) {
  if (!button) return;
  button.title = text;
  button.setAttribute('aria-label', text);
}

const dock = $('#dock');
const composer = $('#composer');
const input = $('#composer textarea');
const imageFileInput = $('#image-file');
const attachBtn = $('#attach');
const micBtn = $('#mic');
const composerImgs = $('#composer-imgs');
const emojiBtn = $('#emoji');
const emojiPop = $('#emoji-pop');
let pendingImages = [];
let voiceRec = null;
let voiceActive = false;
let nativeRecording = false;
let asrEngine = 'web';
let asrAutoSend = true;
let asrLang = 'auto';

function applyUiLabels() {
  for (const button of document.querySelectorAll('button')) {
    if (ui[button.id]) label(button, ui[button.id]);
  }
  input.placeholder = '';
  input.setAttribute('aria-label', ui.chat);
  if (emojiPop) emojiPop.setAttribute('aria-label', ui.emoji);
}
applyUiLabels();

function autoSizeInput() {
  input.style.height = 'auto';
  const next = Math.min(92, Math.max(20, input.scrollHeight));
  input.style.height = `${next}px`;
  const composerH = composer.offsetHeight || 32;
  const offset = `${2 + composerH + 6}px`;
  if (emojiPop) emojiPop.style.bottom = offset;
  if (composerImgs) composerImgs.style.bottom = offset;
}
input.addEventListener('input', autoSizeInput);
input.addEventListener('keydown', e => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    composer.requestSubmit();
  }
});

function compressImageFile(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error('read_failed'));
    reader.onload = () => {
      const img = new Image();
      img.onerror = () => reject(new Error('decode_failed'));
      img.onload = () => {
        const maxSide = 1280;
        let w = img.naturalWidth || img.width;
        let h = img.naturalHeight || img.height;
        if (w > maxSide || h > maxSide) {
          const ratio = Math.min(maxSide / w, maxSide / h);
          w = Math.max(1, Math.round(w * ratio));
          h = Math.max(1, Math.round(h * ratio));
        }
        const canvas = document.createElement('canvas');
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext('2d');
        ctx.drawImage(img, 0, 0, w, h);
        resolve(canvas.toDataURL('image/jpeg', 0.82));
      };
      img.src = reader.result;
    };
    reader.readAsDataURL(file);
  });
}

function renderComposerImages() {
  if (!composerImgs) return;
  if (!pendingImages.length) {
    composerImgs.hidden = true;
    composerImgs.replaceChildren();
    return;
  }
  const frag = document.createDocumentFragment();
  pendingImages.forEach((url, idx) => {
    const wrap = document.createElement('div');
    wrap.className = 'composer-thumb';
    const img = document.createElement('img');
    img.src = url;
    img.alt = `image ${idx + 1}`;
    const rm = document.createElement('button');
    rm.type = 'button';
    rm.textContent = '×';
    rm.setAttribute('aria-label', ui.dismiss);
    rm.addEventListener('click', () => {
      pendingImages.splice(idx, 1);
      renderComposerImages();
    });
    wrap.append(img, rm);
    frag.append(wrap);
  });
  composerImgs.replaceChildren(frag);
  composerImgs.hidden = false;
}

async function addImageFiles(files) {
  for (const file of files) {
    if (pendingImages.length >= 4) break;
    if (!file || !file.type?.startsWith('image/')) continue;
    try {
      const dataUrl = await compressImageFile(file);
      pendingImages.push(dataUrl);
    } catch {}
  }
  renderComposerImages();
}

attachBtn?.addEventListener('click', () => imageFileInput?.click());

function stopVoice() {
  voiceActive = false;
  micBtn?.setAttribute('aria-pressed', 'false');
  try { voiceRec?.stop(); } catch {}
}

function startWebVoice(autoSendOnEnd = false) {
  const SpeechRec = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!SpeechRec) {
    bubble('当前系统环境不支持内置语音识别，可在「模型与连接」切换离线或独立转写 API。');
    return;
  }
  clearSpeech();
  const rec = new SpeechRec();
  rec.lang = asrLang && asrLang !== 'auto' ? asrLang : (navigator.language || 'zh-CN');
  rec.interimResults = true;
  rec.continuous = false;
  if (motion.busy) pauseChat();
  const baseText = input.value ? input.value + ' ' : '';
  voiceRec = rec;
  voiceActive = true;
  micBtn?.setAttribute('aria-pressed', 'true');
  bubble('正在听你说…', { sticky: true });
  rec.onresult = ev => {
    let transcript = '';
    for (let i = 0; i < ev.results.length; i++) {
      transcript += ev.results[i][0]?.transcript || '';
    }
    input.value = (baseText + transcript).trim();
    autoSizeInput();
  };
  rec.onerror = ev => {
    stopVoice();
    if (ev.error === 'not-allowed') bubble('麦克风权限被拒绝，请在系统设置中允许访问麦克风。');
    else bubble('语音识别未成功，请重试或直接打字。');
  };
  rec.onend = () => {
    const finalText = input.value.trim();
    stopVoice();
    if ($('#reply')?.textContent === translateText(uiLang, '正在听你说…')) bubble('');
    if (finalText) {
      if (autoSendOnEnd && configured && !baseText) {
        composer.requestSubmit();
      } else {
        input.focus();
      }
    }
  };
  try {
    rec.start();
  } catch {
    stopVoice();
    bubble('无法启动麦克风语音识别。');
  }
}

async function startNativeVoice(fromHotkey = false) {
  if (nativeRecording) return;
  clearSpeech();
  nativeRecording = true;
  voiceActive = true;
  micBtn?.setAttribute('aria-pressed', 'true');
  if (motion.awake && !basePose()) action('curious');
  bubble(fromHotkey ? '正在聆听（松开结束）…' : '正在录音，再点一次结束…', { sticky: true });
  try {
    await invoke('asr_start_recording');
    if (motion.busy) pauseChat();
  } catch (err) {
    nativeRecording = false;
    voiceActive = false;
    micBtn?.setAttribute('aria-pressed', 'false');
    bubble(`无法启动麦克风录音（${err}）`);
  }
}

async function finishNativeVoice(autoSend = false) {
  if (!nativeRecording) return;
  nativeRecording = false;
  voiceActive = false;
  micBtn?.setAttribute('aria-pressed', 'false');
  bubble('正在识别语音…', { sticky: true });
  try {
    const res = await invoke('asr_stop_and_transcribe');
    const text = String(res?.text || '').trim();
    if (!text) {
      bubble(res?.tooShort ? '' : '未识别到有效语音，请重试。');
      return;
    }
    bubble('');
    if (autoSend && configured && !input.value.trim()) {
      input.value = text;
      autoSizeInput();
      composer.requestSubmit();
    } else {
      const base = input.value.trim();
      input.value = base ? `${base} ${text}` : text;
      autoSizeInput();
      if (composer.hidden) {
        composing = true;
        composer.hidden = false;
        document.body.classList.add('is-composing');
        dock.classList.remove('is-visible');
        actor.setListening?.(true);
      }
      input.focus();
    }
  } catch (err) {
    bubble(`语音识别失败：${err}`);
  }
}

micBtn?.addEventListener('click', () => {
  if (asrEngine !== 'web') {
    if (nativeRecording) {
      finishNativeVoice(false);
    } else {
      startNativeVoice(false);
    }
    return;
  }
  if (voiceActive) {
    stopVoice();
    return;
  }
  startWebVoice(false);
});
imageFileInput?.addEventListener('change', async () => {
  const files = Array.from(imageFileInput.files || []);
  imageFileInput.value = '';
  if (files.length) await addImageFiles(files);
  input.focus();
});
input.addEventListener('paste', async e => {
  const items = Array.from(e.clipboardData?.items || []);
  const imageFiles = items
    .filter(it => it.kind === 'file' && it.type.startsWith('image/'))
    .map(it => it.getAsFile())
    .filter(Boolean);
  if (imageFiles.length) {
    e.preventDefault();
    await addImageFiles(imageFiles);
  }
});

function setEmojiOpen(open) {
  if (!emojiPop || !emojiBtn) return;
  emojiPop.hidden = !open;
  emojiBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
}

function emojiGroupLabel(group) {
  if (group === 'qq-style') return '默认';
  if (group === 'custom') return '自定义';
  return group;
}

function renderEmojiPicker() {
  if (!emojiPop || !emojiBtn) return;
  const stickers = getStickers();
  if (!stickers.length) {
    emojiBtn.hidden = true;
    return;
  }
  emojiBtn.hidden = false;
  const groups = [...new Set(stickers.map(s => s.group))];
  const frag = document.createDocumentFragment();

  if (groups.length > 1) {
    const tabs = document.createElement('div');
    tabs.className = 'emoji-tabs';
    groups.forEach((g, idx) => {
      const tab = document.createElement('button');
      tab.type = 'button';
      tab.className = 'emoji-tab' + (idx === 0 ? ' is-active' : '');
      tab.dataset.group = g;
      tab.textContent = emojiGroupLabel(g);
      tabs.append(tab);
    });
    frag.append(tabs);
  }

  groups.forEach((g, idx) => {
    const grid = document.createElement('div');
    grid.className = 'emoji-grid';
    grid.dataset.panel = g;
    if (idx > 0) grid.hidden = true;
    for (const s of stickers.filter(item => item.group === g)) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'emoji-item';
      btn.dataset.insert = `[${s.name}]`;
      btn.title = `[${s.name}]`;
      btn.setAttribute('aria-label', s.name);
      const img = document.createElement('img');
      img.src = s.url;
      img.alt = `[${s.name}]`;
      img.draggable = false;
      btn.append(img);
      grid.append(btn);
    }
    frag.append(grid);
  });

  emojiPop.replaceChildren(frag);
}

async function refreshUserStickers() {
  try {
    const custom = await invoke('list_user_stickers');
    const byName = new Map(BUILTIN_STICKERS.map(s => [s.name, s]));
    if (Array.isArray(custom)) {
      for (const s of custom) {
        if (s && typeof s.name === 'string' && typeof s.url === 'string') {
          byName.set(s.name, s);
        }
      }
    }
    setStickers([...byName.values()]);
    renderEmojiPicker();
  } catch {}
}

function initEmojiPicker() {
  if (!emojiPop || !emojiBtn) return;
  renderEmojiPicker();

  emojiBtn.addEventListener('click', async () => {
    const opening = emojiPop.hidden;
    if (opening) await refreshUserStickers();
    setEmojiOpen(opening);
    input.focus();
  });
  emojiPop.addEventListener('click', e => {
    const tab = e.target.closest?.('.emoji-tab');
    if (tab) {
      const group = tab.dataset.group;
      for (const t of emojiPop.querySelectorAll('.emoji-tab')) {
        t.classList.toggle('is-active', t.dataset.group === group);
      }
      for (const p of emojiPop.querySelectorAll('.emoji-grid')) {
        p.hidden = p.dataset.panel !== group;
      }
      return;
    }
    const btn = e.target.closest?.('.emoji-item');
    if (!btn) return;
    const token = btn.dataset.insert || '';
    if (!token) return;
    const start = input.selectionStart ?? input.value.length;
    const end = input.selectionEnd ?? input.value.length;
    input.value = input.value.slice(0, start) + token + input.value.slice(end);
    autoSizeInput();
    const caret = start + token.length;
    input.focus();
    try { input.setSelectionRange(caret, caret); } catch {}
  });
}
initEmojiPicker();

let press;
let configured = false;
let near = false;
let composing = false;
let dockMode = 'hover';
let dockPos = 'bottom';
let roamMode = 'calm';
let roamTimer = null;
let affectState = { valence: 0.22, arousal: 0.32, energy: 0.72, moodLabel: '平静温和' };
let fadeDelay = 1000;
let hoverTimer = null;
let leaveTimer = null;
let bubbleTimer = null;
let typeTimer = null;
let speechState = null;
let activeAsk = null;
let alarmTimer = null;
let alarmChecking = false;
let bubbleHover = false;
const reading=readingClock();
let typingSpeed=100, readingSpeed=100, avoidMode='off', yieldScreen=false;
let lastShift=-Infinity, obstructed=0, checkingArea=false, shiftBack=null, bubbleBase=290;
function yieldToScreen(value){
  if (yieldScreen===value) return;
  yieldScreen=value;
  document.documentElement.classList.toggle('yield-fullscreen',value);
  if(value) {hit=false; pauseReader();} else resumeReader();
}
async function checkArea(manual=false) {
  if(composing || voiceActive || activeAsk){yieldToScreen(false);return;}
  if(checkingArea || press || ragdoll || walker || moveInFlight) return;
  const mode=avoidMode;
  if(!manual && mode!=='auto' && !shiftBack) return;
  checkingArea=true;
  try{
    const s=await invoke('avoidance_area');
    if(!s || press || ragdoll || walker || composing || voiceActive || activeAsk || mode!==avoidMode) return;
    const now=performance.now();
    if(shiftBack && !manual){
      if(now<shiftBack.until || bubbleHover) return;
      const old=shiftBack;shiftBack=null;
      if(Math.abs(s.winX-old.dest)<4 && old.x>=s.minX && old.x<=s.maxX && old.y>=s.workY && old.y<=s.railY) moveWindowAsync(old.x,old.y);
      lastShift=now;
      return;
    }
    const spot=escapeSpot(s,manual);
    yieldToScreen(spot==='fullscreen');
    if(!spot || yieldScreen || bubbleHover || hoveringPetOrDock && !manual){obstructed=0;return;}
    if(!manual && (now-lastShift<15000 || ++obstructed<3))return;
    if(manual)shiftBack={x:s.winX,y:s.winY,dest:spot.x,until:now+30000};
    lastShift=now;obstructed=0;
    moveWindowAsync(spot.x,spot.y);
  } catch {} finally { checkingArea=false; }
}
async function fitReply(){
  const el=$('#bubble');
  if(el.hidden) return;
  const s=await invoke('get_spatial_state').catch(()=>null);
  if(!s || el.hidden || !s.winW)return;
  const ratio=s.winW/innerWidth;
  const a=Math.max(0,(s.workX-s.winX)/ratio), b=Math.min(innerWidth,(s.workX+s.workW-s.winX)/ratio);
  const top=Math.max(0,(s.workTop-s.winY)/ratio);
  el.style.setProperty('--room',Math.max(140,b-a-8)+'px');
  el.style.left=Math.max(a+4+el.offsetWidth/2,Math.min(innerWidth/2,b-4-el.offsetWidth/2))+'px';
  el.style.bottom=Math.max(6,Math.min(bubbleBase,innerHeight-top-el.offsetHeight-5))+'px';
}

let hoveringPetOrDock = false;
let ragdoll = null;
let walker = null;
let lastPhysicsSummary = '';
let moveInFlight = false;

function stopWalk() {
  if (!walker) return;
  if (configured) invoke('record_walk', {
    started: walker.started, ended: Math.floor(Date.now() / 1000), running: walker.gait === 'run',
  }).catch(() => {});
  walker = null;
  actor.setLocomotion?.(null, 0);
}

function stopRagdoll() {
  ragdoll = null;
  actor.setRagdoll?.(0);
}

function moveWindowAsync(x, y) {
  if (moveInFlight) return;
  moveInFlight = true;
  invoke('move_window', { x: Math.round(x), y: Math.round(y) })
    .catch(() => {})
    .finally(() => { moveInFlight = false; });
}

async function startTaskbarMove(target, gait = 'walk') {
  if (avoidMode==='lock' || ragdoll || press || !motion.awake) return;
  const sp = await invoke('get_spatial_state').catch(() => null);
  if (!sp || !motion.awake || press || ragdoll) return;
  const span = Math.max(1, sp.maxX - sp.minX);
  let targetWinX;
  if (target === 'left') targetWinX = sp.minX + span * 0.14;
  else if (target === 'center') targetWinX = sp.minX + span * 0.50;
  else if (target === 'right') targetWinX = sp.minX + span * 0.86;
  else if (typeof target === 'number' && Number.isFinite(target)) {
    targetWinX = Math.max(sp.minX, Math.min(sp.maxX, target - sp.winW / 2));
  } else return;
  if (Math.abs(targetWinX - sp.winX) < 14) return;
  const facing = targetWinX > sp.winX ? 1 : -1;
  stopWalk();
  walker = {
    started: Math.floor(Date.now() / 1000),
    x: sp.winX,
    railY: sp.railY,
    targetX: targetWinX,
    speed: gait === 'run' ? 160 : 68,
    gait,
    facing,
  };
  actor.setLocomotion?.(gait, facing);
}

function classifyForce(peakSpeed, wallCount, maxAltitude) {
  if (peakSpeed >= 1450 || wallCount >= 2) return ['hard', '猛力甩飞'];
  if (peakSpeed >= 720 || wallCount >= 1) return ['medium', '用力丢出去'];
  if (peakSpeed >= 240 || maxAltitude >= 240) return ['light', '轻轻抛起'];
  return ['gentle', '轻轻放回任务栏'];
}

async function startRagdollDrop() {
  const [vel, sp] = await Promise.all([
    invoke('take_release_velocity').catch(() => [0, 0]),
    invoke('get_spatial_state').catch(() => null),
  ]);
  if (!sp) return;
  const [vx, vy] = Array.isArray(vel) ? vel : [0, 0];
  const peakSpeed = Math.hypot(vx, vy);
  if (sp.altitude <= 2 && peakSpeed < 90) return;

  stopWalk();
  ragdoll = {
    x: sp.winX,
    y: sp.winY,
    vx,
    vy,
    angle: Math.max(-28, Math.min(28, vx * 0.018)),
    angVel: vx * 0.04,
    bounds: sp,
    peakSpeed,
    maxAltitude: sp.altitude,
    wallHits: [],
    bounces: 0,
  };
  if (peakSpeed >= 650) actor.perform?.('flustered', sleep);
}

async function finishRagdoll(r) {
  const wallSet = [...new Set(r.wallHits)];
  const [forceLevel, forceZh] = classifyForce(r.peakSpeed, r.wallHits.length, r.maxAltitude);
  const wallText = wallSet.length ? `撞到了${wallSet.join('、')}` : '没有撞到屏幕边缘';
  const summary = `被${forceZh}（初速度约 ${Math.round(r.peakSpeed)} px/s，最高离地 ${Math.round(r.maxAltitude)} px，${wallText}）`;
  lastPhysicsSummary = summary;
  stopRagdoll();
  await invoke('move_window', { x: Math.round(r.x), y: Math.round(r.bounds.railY) }).catch(() => {});

  if (forceLevel === 'hard' || wallSet.length >= 1) {
    actor.perform?.('dizzy', sleep);
  } else if (forceLevel === 'medium') {
    actor.perform?.('surprised', sleep);
  }

  const notifyModel = configured && (forceLevel === 'medium' || forceLevel === 'hard' || wallSet.length > 0);
  try {
    const reply = await invoke('report_physics', {
      forceLevel,
      peakSpeed: r.peakSpeed,
      maxAltitude: Math.round(r.maxAltitude),
      wallHits: wallSet,
      summary,
      notifyModel,
    });
    if (typeof reply === 'string' && reply.trim()) {
      speak(reply);
    }
  } catch {}
}

function stepPhysics(dt) {
  if (ragdoll) {
    const r = ragdoll;
    const b = r.bounds;
    r.vy += 2400 * dt;
    r.vx *= Math.pow(0.992, dt * 60);
    r.x += r.vx * dt;
    r.y += r.vy * dt;

    if (r.x < b.minX) {
      r.x = b.minX;
      if (Math.abs(r.vx) > 140) r.wallHits.push('屏幕左侧边缘');
      r.vx = Math.abs(r.vx) * 0.62;
      r.angVel += 260;
    } else if (r.x > b.maxX) {
      r.x = b.maxX;
      if (Math.abs(r.vx) > 140) r.wallHits.push('屏幕右侧边缘');
      r.vx = -Math.abs(r.vx) * 0.62;
      r.angVel -= 260;
    }

    if (r.y < b.workY) {
      r.y = b.workY;
      if (Math.abs(r.vy) > 140) r.wallHits.push('屏幕顶部边缘');
      r.vy = Math.abs(r.vy) * 0.55;
      r.angVel += (r.vx >= 0 ? 180 : -180);
    }

    const alt = Math.max(0, b.railY - r.y);
    if (alt > r.maxAltitude) r.maxAltitude = alt;

    if (r.y >= b.railY) {
      r.y = b.railY;
      if (r.vy > 320 && r.bounces < 2) {
        r.vy = -r.vy * 0.36;
        r.vx *= 0.68;
        r.bounces++;
        r.angVel *= -0.5;
      } else {
        r.vy = 0;
        r.vx *= Math.pow(0.76, dt * 60);
      }
    }

    const targetAngle = Math.max(-34, Math.min(34, r.vx * 0.022));
    r.angVel += ((targetAngle - r.angle) * 32 - r.angVel * 7.5) * dt;
    r.angle = Math.max(-42, Math.min(42, r.angle + r.angVel * dt));
    actor.setRagdoll?.(r.angle);
    moveWindowAsync(r.x, r.y);

    if (r.y >= b.railY && Math.abs(r.vy) < 12 && Math.abs(r.vx) < 24) {
      const done = r;
      ragdoll = null;
      finishRagdoll(done);
    }
    return;
  }

  if (walker) {
    if (press || !motion.awake) {
      stopWalk();
      return;
    }
    const dx = walker.targetX - walker.x;
    const step = walker.speed * dt;
    if (Math.abs(dx) <= step) {
      walker.x = walker.targetX;
      moveWindowAsync(walker.x, walker.railY);
      stopWalk();
    } else {
      walker.x += Math.sign(dx) * step;
      moveWindowAsync(walker.x, walker.railY);
    }
  }
}

let last = performance.now(), due = last;
function frame(now) {
  if (now >= due - 0.5) {
    const fps = ragdoll || walker || motion.active || near ? 60 : motion.awake ? 24 : 12;
    const interval = 1000 / fps;
    due = Math.max(due + interval, now + interval * 0.48);
    const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
    stepPhysics(dt);
    actor.draw(motion.step(dt));
    last = now;
  }
  requestAnimationFrame(frame);
}

function showDock(immediate = false) {
  if (composing) return;
  clearTimeout(leaveTimer);
  leaveTimer = null;
  if (immediate || dockMode === 'always') {
    dock.classList.add('is-visible');
    return;
  }
  if (dock.classList.contains('is-visible')) return;
  if (!hoverTimer) {
    hoverTimer = setTimeout(() => {
      hoverTimer = null;
      if (!composing && (hoveringPetOrDock || dockMode === 'always')) {
        dock.classList.add('is-visible');
      }
    }, 120);
  }
}

function scheduleHideDock() {
  clearTimeout(hoverTimer);
  hoverTimer = null;
  if (dockMode === 'always' || composing || press) return;
  if (!dock.classList.contains('is-visible')) return;
  if (!leaveTimer) {
    leaveTimer = setTimeout(() => {
      leaveTimer = null;
      if (!hoveringPetOrDock && dockMode !== 'always' && !composing && !press) {
        dock.classList.remove('is-visible');
      }
    }, fadeDelay);
  }
}

let personalActivity=null;
let idleActTimer = null;
let idleHoldTimer = null;
let ambientBrowserAct = null;
let pinned = null, transient = null, recentMood = null, moodAt = -Infinity;
let poseWrite = Promise.resolve();
const sleepActs = new Set(['sleep','bed','go-to-bed','上床','上床睡觉','睡觉','睡眠','打盹']);
const basePose = () => pinned || ambientBrowserAct || transient;
function pinPose(next) {
  if (pinned === next) return;
  pinned = next;
  const args = { activity: next || '', profile };
  poseWrite = poseWrite.then(() => invoke('stable_activity', args)).catch(() => {});
}
function choosePosture(value) {
  clearIdleHold();
  if (sleepActs.has(value)) { sleep(true); return true; }
  if (!motion.awake) sleep(false);
  const key = ({'阅读':'browse-read','看书':'browse-read','发呆':'look','思考':'ponder'})[value] || value;
  if (!poses.has(key) && !['wake','stand','起床','醒来'].includes(key)) {
    return actor.perform?.(key, sleep);
  }
  pinPose(poses.has(key) ? key : null);
  if (['wake','stand','起床','醒来'].includes(key)) { actor.setActivity?.(null); return true; }
  return actor.setActivity?.(key) || actor.perform?.(key, sleep);
}
function startThinking() {
  if (motion.awake && !basePose()) actor.setActivity?.('ponder');
}
async function checkRecovery(message) {
  if (!configured) return;
  try {
    const rows = await invoke('life_settings',{action:'unfinished',value:null});
    if (!motion.busy && !activeAsk && (rows.length || message)) bubble(rows.length ? '上次还有没答完的消息。打开设置里的对话可以查看或继续。' : message);
  } catch { if (message) bubble(message); }
}

function clearIdleHold() {
  transient = null;
  clearTimeout(idleHoldTimer);
  idleHoldTimer = null;
}

function restoreAmbientActivity() {
  if (!motion.awake || motion.busy || press || ragdoll || walker) return;
  if (basePose()) {
    actor.setActivity?.(basePose());
  } else {
    actor.setActivity?.(null);
  }
}

function pickIdleAct() {
  const energy = Number(affectState.energy ?? 0.72);
  const valence = Number(affectState.valence ?? 0.15);
  let pool;
  if (personalActivity && energy >= .35 && Math.random()<.55 && performance.now()-personalActivity.since<90000) return personalActivity.pose;
  if (energy < 0.35) {
    pool = ['sleepy', 'sip-tea', 'soft-sigh'];
  } else if (valence < -0.22) {
    pool = ['worried-soft', 'soft-sigh', 'ponder'];
  } else if (valence > 0.42) {
    pool = ['sip-tea', 'music-sway', 'fan', 'shy-fan', 'gentle-cheer'];
  } else {
    pool = ['sip-tea', 'browse-read', 'music-sway', 'jot-note', 'fan', 'look'];
  }
  return pool[Math.floor(Math.random() * pool.length)];
}

function scheduleIdleAct() {
  clearTimeout(idleActTimer);
  const delayMs = 18000 + Math.random() * 18000;
  idleActTimer = setTimeout(() => {
    idleActTimer = null;
    if (
      !pinned && motion.awake && !motion.busy && !composing && !press && !ragdoll && !walker &&
      $('#bubble').hidden && !document.hidden
    ) {
      if (ambientBrowserAct) {
        actor.setActivity?.(ambientBrowserAct);
      } else {
        const act = pickIdleAct();
        if (actor.setActivity?.(act)) {
          clearIdleHold();
          transient = act;
          idleHoldTimer = setTimeout(() => {
            idleHoldTimer = null;
            transient = null;
            if (!motion.busy) restoreAmbientActivity();
          }, 6500 + Math.random() * 4000);
        } else {
          actor.perform?.(act, v => sleep(v, true));
        }
      }
    }
    scheduleIdleAct();
  }, delayMs);
}

async function syncAffectEmbodiment() {
  if (!configured) return;
  try {
    const res = await invoke('get_frontier_state');
    if (res?.affect && typeof res.affect === 'object') {
      affectState = { ...affectState, ...res.affect };
      personalActivity = res.activity?.pose ? {...res.activity,since:performance.now()} : null;
    }
  } catch {}
}

function scheduleRoam() {
  clearTimeout(roamTimer);
  roamTimer = null;
  if (roamMode === 'off') return;
  // Energy & arousal smoothly modulate autonomous roaming cadence
  const energyFactor = Math.max(0.55, Math.min(1.65, 1.5 - (Number(affectState.energy) || 0.7) * 0.75));
  const baseDelay = roamMode === 'free'
    ? (8000 + Math.random() * 10000)
    : (28000 + Math.random() * 27000);
  const delayMs = Math.round(baseDelay * energyFactor);
  roamTimer = setTimeout(async () => {
    roamTimer = null;
    if (roamMode === 'off') return;
    if (!yieldScreen && !shiftBack && avoidMode!=='lock' && !basePose() && !ragdoll && !press && !composing && !walker && !motion.busy && motion.awake) {
      const sp = await invoke('get_spatial_state').catch(() => null);
      if (sp && sp.altitude <= 6) {
        const span = Math.max(1, sp.maxX - sp.minX);
        const step = (0.14 + Math.random() * 0.28) * span;
        const dir = sp.rx < 0.22 ? 1 : sp.rx > 0.78 ? -1 : (Math.random() < 0.5 ? -1 : 1);
        const destFootX = Math.max(sp.minX + sp.winW / 2, Math.min(sp.maxX + sp.winW / 2, sp.footX + dir * step));
        const gait = roamMode === 'free' && Math.random() < 0.24 ? 'run' : 'walk';
        startTaskbarMove(destFootX, gait);
      }
    }
    scheduleRoam();
  }, delayMs);
}

let profile = '', inboxTimer;
async function roomForMessage(){
  const area=await invoke('avoidance_area');
  return !!area && calmDesktop(area,escapeSpot(area)==='fullscreen');
}
const inbox = createInbox({
  storage:{getItem:key=>localStorage.getItem(key),setItem:(key,value)=>localStorage.setItem(key,value)},
  recheck:roomForMessage,
  request: (profile, ack) => invoke('reflection_inbox', { profile, ack }),
  available: () => !yieldScreen && configured && motion.awake && !motion.busy && !composing &&
    !press && !ragdoll && !voiceActive && !activeAsk && !chatRunning && !walker && $('#bubble').hidden && !document.hidden,
  show(reply) {
    speak(reply);
  },
});

function listenForReflections(seconds) {
  clearInterval(inboxTimer);
  inbox.select(seconds > 0 ? profile : '');
  if (!profile || !seconds) return;
  const poll = async () => {
    try {
      if(!await roomForMessage())return;
      await inbox.poll();
    } catch(err){console.warn('Inbox unavailable',err);}
  };
  inboxTimer = setInterval(poll, 4000);
  poll();
}

function applySettings(payload) {
  if (!payload) return;
  if (typeof payload.configured === 'boolean') configured = payload.configured;
  if (typeof payload.profile === 'string') {
    if (profile !== payload.profile) {
      bedtimeActive=false;restSerial++;
      pinned = null;
      ambientBrowserAct = null;
      recentMood = null;
      clearIdleHold();
      actor.setActivity?.(null);
    }
    profile = payload.profile;
    if (poses.has(payload.activity)) pinned = payload.activity;
    if (typeof payload.sleeping === 'boolean') sleep(payload.sleeping, false);
    listenForReflections(payload.autonomySeconds);
  }
  const s = payload.settings;
  if (!s) return;
  typingSpeed=s.typingSpeed||100;readingSpeed=s.readingSpeed||100;
  avoidMode=s.avoidMode||'off';
  if(avoidMode!=='auto') yieldToScreen(false);
  if(avoidMode==='lock'){stopWalk();shiftBack=null;}
  if (s.asrEngine) asrEngine = s.asrEngine;
  asrAutoSend = s.asrAutoSend !== false;
  if (s.asrLanguage) asrLang = s.asrLanguage;
  const nextLanguage = typeof s.uiLanguage === 'string' ? s.uiLanguage : 'auto';
  if (!domI18n) {
    domI18n = startDomI18n(nextLanguage);
    uiLang = domI18n.locale;
    ui = strings(uiLang);
    applyUiLabels();
  } else if (nextLanguage !== domI18n.raw) {
    domI18n.setLanguage(nextLanguage);
    uiLang = domI18n.locale;
    ui = strings(uiLang);
    applyUiLabels();
    renderComposerImages();
  }
  if (s.figureMode && actor.setFigure) {
    actor.setFigure(s.figureMode).then(restoreAmbientActivity).catch(err => console.warn('Switch figure failed', err));
  }
  const nextRoam = ['off', 'calm', 'free'].includes(s.roamMode) ? s.roamMode : 'calm';
  if (nextRoam !== roamMode || (!roamTimer && nextRoam !== 'off')) {
    roamMode = nextRoam;
    if (roamMode === 'off') {
      clearTimeout(roamTimer);
      roamTimer = null;
      stopWalk();
    } else {
      scheduleRoam();
    }
  }
  dockMode = s.dockMode === 'always' ? 'always' : 'hover';
  dockPos = s.dockPos === 'side' ? 'side' : 'bottom';
  fadeDelay = Number(s.fadeDelay) || 1000;
  const scale = Math.max(40, Math.min(150, Number(s.scale) || 100));
  $('#actor').style.transform = `scale(${scale / 100})`;
  dock.style.width = `${Math.round(160 + 88 * (scale / 100))}px`;
  const bubbleBottom = Math.min(350, Math.max(88, Math.round(268 * (scale / 100) + 22)));
  bubbleBase=bubbleBottom;
  $('#bubble').style.bottom = `${bubbleBottom}px`;
  const thinkCloud = $('#think-cloud');
  if (thinkCloud) thinkCloud.style.bottom = `${Math.max(84, bubbleBottom - 16)}px`;
  if (dockMode === 'always' && !composing) {
    clearTimeout(leaveTimer);
    leaveTimer = null;
    dock.classList.add('is-visible');
  } else if (!hoveringPetOrDock && !composing) {
    dock.classList.remove('is-visible');
  }
}

let bedtimeActive=false, restSerial=0, checkingRest=false;
async function checkBedtime(){
  if(checkingRest || !profile) return;
  const id=restSerial, current=profile;
  checkingRest=true;
  try{
    const result=await invoke('life_settings',{action:'daily',value:JSON.stringify({op:'bedtime'})});
    if(current!==profile || id!==restSerial || typeof result?.sleeping!=='boolean')return;
    bedtimeActive=Boolean(result.bedtimeActive);
    if(result.sleeping===motion.awake) sleep(result.sleeping,false);
  }catch{}finally{checkingRest=false;}
}
function sleep(value, notify = true) {
  if (notify && bedtimeActive && value) return;
  if (notify) {restSerial++;if(!value) bedtimeActive=false;}
  if (value === motion.awake) {
    if (value && motion.held) motion.grab(false);
    motion.sleep(value);
    if (value) { stopWalk(); clearIdleHold(); if (notify) pinPose(null); }
    else restoreAmbientActivity();
  }
  if (notify) invoke('sync_pet_state', { sleeping: !motion.awake }).catch(() => {});
}

function action(kind) {
  if (!motion.awake) return;
  motion.play(kind);
}

const TYPE_PAUSE = /[,.!?;:…，。！？；：、]/;

function clearAsk(sendDismiss = false) {
  const prev = activeAsk;
  activeAsk = null;
  const box = $('#ask-options');
  if (box) {
    box.hidden = true;
    box.replaceChildren();
  }
  if (sendDismiss && prev) {
    invoke('answer_pet_ask', { id: prev.id, dismissed: true }).catch(() => {});
  }
}

function showPetAsk({ id, question, options }) {
  if (!id || !question || !Array.isArray(options) || !options.length) return;
  setThinkingCloud(false);
  clearSpeech();
  clearAsk(true);
  activeAsk = { id, question, options };
  if (motion.awake && !basePose()) motion.play('curious', 1.4);
  renderReply(question);
  const box = $('#ask-options');
  if (box) {
    const frag = document.createDocumentFragment();
    options.forEach((opt, index) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'ask-opt';
      btn.textContent = opt;
      btn.addEventListener('click', e => {
        e.stopPropagation();
        const current = activeAsk;
        if (!current || current.id !== id) return;
        clearAsk(false);
        setThinkingCloud(true);
        invoke('answer_pet_ask', { id, index, choice: opt }).catch(() => {});
      });
      frag.append(btn);
    });
    box.replaceChildren(frag);
    box.hidden = false;
  }
  $('#reply').scrollTop = 0;
  $('#bubble').hidden = false;
}

function startAlarmPolling() {
  clearInterval(alarmTimer);
  alarmTimer = setInterval(async () => {
    if (!configured || alarmChecking) return;
    if (motion.busy || activeAsk) return;
    alarmChecking = true;
    try {
      const res = await invoke('poll_alarms', { ack: null });
      const due = Array.isArray(res?.due) ? res.due : [];
      if (due.length > 0) {
        const first = due[0];
        await invoke('poll_alarms', { ack: first.id }).catch(() => {});
        if (!motion.awake && !bedtimeActive) sleep(false);
        speak(`[wave] 提醒时间到啦：${first.label}`);
      }
    } catch {} finally {
      alarmChecking = false;
    }
  }, 2500);
}

function setThinkingCloud(active, label = '') {
  const cloud = $('#think-cloud');
  const tag = $('#think-label');
  if (cloud) cloud.hidden = !active;
  if (tag) {
    const text = active && typeof label === 'string' ? label.trim() : '';
    tag.textContent = text;
    tag.hidden = !text;
  }
  if (active) {
    clearSpeech();
    clearAsk(false);
    $('#bubble').hidden = true;
  }
}

function clearSpeech() {
  reading.set(0);
  clearTimeout(bubbleTimer);
  clearTimeout(typeTimer);
  bubbleTimer = null;
  typeTimer = null;
  speechState = null;
  $('#bubble').classList.remove('has-more');
}

function pauseReader(){reading.pause();clearTimeout(bubbleTimer);bubbleTimer=null;}
function scheduleBubbleHide(ms) {
  reading.set(ms*readingSpeed/100);
  resumeReader();
}
function resumeReader(){
  if(bubbleHover || yieldScreen || activeAsk || $('#bubble').hidden) return;
  const ms=reading.resume();
  clearTimeout(bubbleTimer);
  bubbleTimer = null;
  if (!ms || ms <= 0) return;
  bubbleTimer = setTimeout(() => {
    bubbleTimer = null;
    if (bubbleHover || yieldScreen) return;
    if (speechState && speechState.index + 1 < speechState.beats.length) {
      playSpeechBeat(speechState.index + 1);
      return;
    }
    clearSpeech();
    $('#bubble').hidden = true;
    if (motion.awake) restoreAmbientActivity();
  }, ms);
}

function renderReply(text) {
  const el = $('#reply');
  if (!text) {
    el.textContent = '';
    return;
  }
  el.replaceChildren(renderStickerFragment(text));
}

function finishCurrentBeat() {
  if (!speechState) return;
  clearTimeout(typeTimer);
  typeTimer = null;
  const beat = speechState.beats[speechState.index];
  speechState.shown = beat.text.length;
  speechState.done = true;
  renderReply(beat.text);
  const isLast = speechState.index >= speechState.beats.length - 1;
  scheduleBubbleHide(beatHoldMs(beat.text, isLast));
}

function playSpeechBeat(index) {
  if (!speechState || index >= speechState.beats.length) {
    clearSpeech();
    $('#bubble').hidden = true;
    return;
  }
  clearTimeout(bubbleTimer);
  clearTimeout(typeTimer);
  bubbleTimer = null;
  typeTimer = null;

  reading.set(0);
  const beat = speechState.beats[index];
  speechState.index = index;
  speechState.shown = 0;
  speechState.done = false;

  const total = speechState.beats.length;
  $('#bubble').classList.toggle('has-more', total > 1);

  const layer = dialogueLayer(motion.awake, basePose(), beat);
  if (!bedtimeActive && layer.release) choosePosture('wake');
  else if (!bedtimeActive && layer.next && layer.next !== basePose()) choosePosture(layer.next);
  if (!bedtimeActive && layer.gesture) actor.perform?.(layer.gesture, sleep);
  if (beat.mood !== recentMood) { recentMood = beat.mood; moodAt = performance.now(); }
  if (motion.awake) motion.play(beat.mood, Math.min(6, 0.55 + beat.text.length * 0.085), Boolean(basePose()));
  if (!bedtimeActive && layer.move) startTaskbarMove(layer.move.target, layer.move.gait);

  $('#reply').textContent = '';
  $('#reply').scrollTop = 0;
  $('#bubble').hidden = !beat.text;

  if (motion.reduced || !beat.text) {
    finishCurrentBeat();
    return;
  }

  const units = tokenizeTypingUnits(beat.text);
  let pos = 0;
  let rendered = '';
  const step = () => {
    if (!speechState || speechState.index !== index) return;
    const unit = units[pos++];
    rendered += unit.token;
    speechState.shown = rendered.length;
    renderReply(rendered);
    if (pos >= units.length) {
      finishCurrentBeat();
      return;
    }
    const delay = unit.isSticker ? 70 : (TYPE_PAUSE.test(unit.token) ? 165 : 46);
    typeTimer = setTimeout(step, delay*100/typingSpeed);
  };
  typeTimer = setTimeout(step, 30);
}

function speak(rawText) {
  setThinkingCloud(false);
  clearSpeech();
  clearAsk(false);
  const beats = speechBeats(rawText, {initialMood:restingMood(affectState, recentMood, performance.now()-moodAt)});
  if (!beats.length) {
    if (/^\s*\[act:(sleep|bed|上床|上床睡觉|睡觉)\]\s*$/i.test(rawText)) sleep(true);
    $('#bubble').hidden = true;
    return;
  }
  const sleepNow = beats.some(b => sleepActs.has(b.act?.trim().toLowerCase()));
  if (sleepNow) {
    sleep(true);
    for (const beat of beats) { delete beat.act; delete beat.move; }
  }
  speechState = { beats, index: 0, shown: 0, done: false };
  playSpeechBeat(0);
}

function bubble(rawText, { sticky = false } = {}) {
  const text = rawText ? translateText(uiLang, rawText) : rawText;
  setThinkingCloud(false);
  clearSpeech();
  clearAsk(false);
  renderReply(text);
  $('#reply').scrollTop = 0;
  $('#bubble').hidden = !text;
  if (text && !sticky) {
    const holdMs = Math.max(5500, Math.min(18000, 3800 + String(text).length * 140));
    scheduleBubbleHide(holdMs);
  }
}

$('#bubble').addEventListener('pointerenter',()=>{bubbleHover=true;pauseReader();});
$('#bubble').addEventListener('pointerleave',()=>{bubbleHover=false;resumeReader();});
$('#bubble').addEventListener('click', e => {
  if (!speechState || e.target.closest('#dismiss')) return;
  if (window.getSelection?.().toString()) return;
  if (!speechState.done) {
    finishCurrentBeat();
    return;
  }
  if (speechState.index + 1 < speechState.beats.length) {
    playSpeechBeat(speechState.index + 1);
  }
});

function fold() {
  stopVoice();
  setEmojiOpen(false);
  pendingImages = [];
  renderComposerImages();
  composing = false;
  actor.setListening?.(false);
  document.body.classList.remove('is-composing');
  composer.hidden = true;
  input.blur();
  if (dockMode === 'always' || hoveringPetOrDock) dock.classList.add('is-visible');
  else scheduleHideDock();
}

function compose() {
  if (!configured && !actor.perform) {
    action('curious');
    bubble(ui.offline);
    return;
  }
  composing = true;
  document.body.classList.add('is-composing');
  clearTimeout(hoverTimer);
  clearTimeout(leaveTimer);
  hoverTimer = leaveTimer = null;
  dock.classList.remove('is-visible');
  composer.hidden = false;
  autoSizeInput();
  input.focus();
}

$('#chat').onclick = compose;
$('#settings').onclick = () => invoke('open_settings').catch(() => {});
$('#fold').onclick = fold;
$('#dismiss').onclick = () => {
  if (activeAsk) clearAsk(true);
  bubble('');
};

document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key === ',') {
    e.preventDefault();
    invoke('open_settings').catch(() => {});
    return;
  }
  if (e.key === 'Escape' && !e.isComposing) {
    if (emojiPop && !emojiPop.hidden) setEmojiOpen(false);
    else if (!composer.hidden) fold();
    else if (!$('#bubble').hidden) {
      if (activeAsk) clearAsk(true);
      bubble('');
    }
  }
});

let chatSerial = 0;
let chatRunning = false;
let chatEpoch = 0;
function pauseChat() {
  clearAsk(true);
  invoke('pause_chat').catch(() => bubble('暂停失败，请重试。'));
}

composer.onsubmit = async e => {
  e.preventDefault();
  setEmojiOpen(false);
  const text = input.value.trim();
  const imagesToSend = pendingImages.slice();
  if (!text && !imagesToSend.length) return;
  if (!imagesToSend.length && ['继续','接着说','继续上次的对话'].includes(text)) {
    const pending=await invoke('life_settings',{action:'unfinished',value:null}).catch(()=>[]);
    if (pending.length && input.value.trim()===text) {
      await invoke('open_settings');
      await window.__TAURI__.event.emit('review-unfinished', null);
      input.value='';
      fold();
      return;
    }
  }
  if (text.startsWith('/act ')) {
    const name = text.slice(5).trim();
    if (!choosePosture(name)) { bubble('? ' + name); return; }
    input.value = '';
    bubble('');
    fold();
    return;
  }
  if (text === '/where') {
    const sp = await invoke('get_spatial_state').catch(() => null);
    input.value = '';
    fold();
    if (sp) {
      const extra = lastPhysicsSummary ? `\n最近体感：${lastPhysicsSummary}` : '';
      bubble(`我在${sp.zoneLabel}（脚底 x=${sp.footX}/${sp.workW}, y=${sp.footY}/${sp.workH}, 离任务栏 ${sp.altitude}px）${extra}`);
    }
    return;
  }
  if (text.startsWith('/walk ') || text.startsWith('/run ')) {
    const gait = text.startsWith('/run ') ? 'run' : 'walk';
    const raw = text.slice(gait.length + 2).trim().toLowerCase();
    const target = ['left', 'center', 'right'].includes(raw) ? raw : Number(raw);
    input.value = '';
    fold();
    if (typeof target === 'string' || Number.isFinite(target)) {
      startTaskbarMove(target, gait);
    } else {
      bubble('用法：/walk left|center|right|<x像素>');
    }
    return;
  }
  if (!configured) { bubble(ui.offline); return; }
  motion.busy = true;
  const serial = ++chatSerial;
  clearSpeech();
  input.value = '';
  autoSizeInput();
  pendingImages = [];
  renderComposerImages();
  fold();
  startThinking();
  setThinkingCloud(true);
  try {
    const result = await invoke('chat', { text, images: imagesToSend.length ? imagesToSend : null });
    if (serial !== chatSerial) return;
    if (motion.awake) actor.setActivity?.(basePose());
    speak(result);
    syncAffectEmbodiment();
  } catch (err) {
    if (serial !== chatSerial || String(err) === 'interrupted') return;
    if (String(err) === 'user_takeover') { bubble('已暂停电脑操作。'); return; }
    if (String(err) === 'paused') return;
    if (motion.awake) actor.setActivity?.(basePose());
    setThinkingCloud(false);
    if (!input.value) input.value = text;
    if (!pendingImages.length && imagesToSend.length) {
      pendingImages = imagesToSend;
      renderComposerImages();
    }
    if (motion.awake && !basePose()) action('sad');
    const code = String(err || '').trim();
    const errHints = {
      model_auth_failed: '暂时无法回复：API 密钥认证失败（401/403），请检查密钥。',
      model_insufficient_balance: '暂时无法回复：模型账户余额不足（402）。',
      model_endpoint_not_found: '暂时无法回复：模型服务地址不存在（404），请检查 URL。',
      model_rate_limited: '暂时无法回复：请求过于频繁（429），请稍后再试。',
      model_request_rejected: '暂时无法回复：模型拒绝了请求（400），请打开设置点「测试连接」查看详细报错。',
      model_timeout: '暂时无法回复：模型响应超时，请稍后再试。',
      model_unavailable: '暂时无法回复：无法连接到模型服务，请检查网络或服务地址。',
      invalid_model_response: '暂时无法回复：模型返回格式异常。',
      incomplete_model_response: '暂时无法回复：模型回复被中断或不完整。',
    };
    bubble(errHints[code] || (code ? `${ui.error}（${code}）` : ui.error));
  } finally {
    if (serial === chatSerial && !chatRunning) {
      setThinkingCloud(false);
      motion.busy = false;
      restoreAmbientActivity();
    }
  }
};

function touched(el) {
  return actor.hit(el);
}

document.addEventListener('pointerdown', e => {
  const zone = touched(e.target);
  if (press || !zone || e.button !== 0) return;
  e.preventDefault();
  press = { id: e.pointerId, x: e.clientX, y: e.clientY, zone, moved: false };
  if (e.isTrusted) $('#actor').setPointerCapture(e.pointerId);
});

function track(x, y) {
  if (press && !press.moved && Math.hypot(press.x - x, press.y - y) > 5) {
    press.moved = true;lastShift=performance.now();shiftBack=null;
    stopWalk();
    stopRagdoll();
    if (!motion.awake && !bedtimeActive) sleep(false);
    if (!bedtimeActive) motion.grab(true);
  }
}

let lastTouch = { zone: '', count: 0, at: 0 };

function end(click) {
  if (!press) return;
  const { moved, zone } = press;
  press = null;
  actor.setDragVelocity?.(0, 0);
  if (motion.held) motion.grab(false);
  if (moved) {
    if (bedtimeActive) return;
    startRagdollDrop();
    return;
  }
  if (!click) return;
  const now = Date.now();
  if (lastTouch.zone === zone && now - lastTouch.at <= 6000) {
    lastTouch.count += 1;
  } else {
    lastTouch = { zone, count: 1, at: now };
  }
  lastTouch.at = now;
  invoke('report_touch', { zone, count: lastTouch.count }).catch(() => {});
  if (!motion.awake) { if (!bedtimeActive) sleep(false); }
  else {
    clearIdleHold();
    const zoneActs = {
      head: ['shy-fan', 'hands-to-cheeks'],
      ear: ['gentle-startle', 'wink'],
      body: ['fan', 'curtsy'],
      paw: ['wave', 'gentle-cheer'],
      tail: ['hop', 'spin'],
    }[zone];
    const picked = zoneActs ? zoneActs[Math.floor(Math.random() * zoneActs.length)] : null;
    if (!picked || !actor.perform?.(picked, v => sleep(v, true))) {
      action(reactions[zone]);
    }
  }
}

document.addEventListener('pointermove', e => { if (press?.id === e.pointerId) track(e.clientX, e.clientY); });
document.addEventListener('pointerup', e => { if (press?.id === e.pointerId) end(true); });
for (const event of ['pointercancel', 'lostpointercapture']) {
  document.addEventListener(event, e => { if (press?.id === e.pointerId) end(false); });
}
window.addEventListener('blur', () => end(false));

let hit = false;
async function pointer() {
  const grab = press?.moved ? [press.x, press.y] : null;
  const previous = hit;
  try {
    const [x, y, held, vx = 0, vy = 0] = await invoke('pointer', { grab, interactive: !yieldScreen && (hit || !!press), scale: devicePixelRatio });
    actor.setDragVelocity?.(held && grab ? vx : 0, held && grab ? vy : 0);
    if (press && !held && grab) end(false);
    const el = document.elementFromPoint(x, y);
    const onActor = !!touched(el);
    const onDock = !!el?.closest('#dock.is-visible button');
    const onUi = !!el?.closest('#composer,#bubble,#emoji-pop,#composer-imgs');
    hoveringPetOrDock = onActor || onDock;
    if (hoveringPetOrDock) showDock(false);
    else scheduleHideDock();
    hit = !yieldScreen && (onActor || onDock || onUi);
    near = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
    motion.gaze((x - innerWidth / 2) / 240, (y - innerHeight + 205) / 190);
  } catch {
    end(false);
    hit = false;
  } finally {
    setTimeout(pointer, hit !== previous ? 0 : press ? 12 : near ? 16 : 45);
  }
}

window.addEventListener('pagehide', () => {
  clearInterval(alarmTimer);
  listenForReflections(0);
  actor.destroy();
}, { once: true });
actor.draw(motion.pose);
requestAnimationFrame(frame);
const initial = await invoke('ready');
applySettings(initial);
if(typeof ResizeObserver!=='undefined')new ResizeObserver(fitReply).observe($('#bubble'));
setInterval(()=>{checkArea();if(!$('#bubble').hidden)fitReply();},650);
restoreAmbientActivity();
checkRecovery();
refreshUserStickers();
syncAffectEmbodiment();
scheduleIdleAct();
startAlarmPolling();
pointer();

try {
  await listen('scheduled-rest', e=>sleep(Boolean(e.payload),false));
  await listen('bedtime-changed',()=>checkBedtime());
  checkBedtime();
  const restTimer=setInterval(checkBedtime,5000);
  window.addEventListener('pagehide',()=>clearInterval(restTimer),{once:true});
  document.addEventListener('visibilitychange',()=>{if(!document.hidden)checkBedtime()});
  const tickDaily=()=>{
    if(configured && !motion.busy && !composing && !press && !walker && !ragdoll && !voiceActive && !activeAsk && $('#bubble').hidden)
      invoke('life_settings',{action:'daily',value:JSON.stringify({op:'tick'})}).catch(()=>{});
  };
  setInterval(()=>{tickDaily();if(!motion.busy && !composing)syncAffectEmbodiment();},60000);
  tickDaily();
  await listen('recovery-status', e => checkRecovery(e.payload));
  await listen('settings-changed', e => applySettings(e.payload));
  await listen('autonomy-changed', e => listenForReflections(e.payload));
  await listen('settings-visibility', e => {
    $('#settings').setAttribute('aria-pressed', String(Boolean(e.payload)));
  });
  await listen('agent-status', e => {
    if (motion.busy && !activeAsk && typeof e.payload === 'string' && e.payload.trim()) {
      setThinkingCloud(true, e.payload.trim());
    }
  });
  await listen('browser-state', e => {
    const payload = e.payload;
    if (payload && typeof payload === 'object') {
      ambientBrowserAct = payload.open && typeof payload.act === 'string' ? payload.act : null;
      if (!pinned && motion.awake && !press && !ragdoll && !idleHoldTimer) {
        if (ambientBrowserAct) {
          clearIdleHold();
          actor.setActivity?.(ambientBrowserAct);
        } else if (!motion.busy) {
          actor.setActivity?.(null);
        }
      }
    }
  });
  await listen('agent-act', e => {
    const act = typeof e.payload === 'string' ? e.payload.trim() : '';
    if (act && motion.awake && !basePose()) {
      clearIdleHold();
      if (!actor.setActivity?.(act) && !actor.perform?.(act, v => sleep(v, true))) {
        motion.play('curious', 1.2);
      }
    }
  });
  await listen('pet-ask', e => {
    if (e.payload && typeof e.payload === 'object') {
      showPetAsk(e.payload);
    }
  });
  await listen('asr-hotkey', e => {
    const phase = e.payload?.phase;
    if (phase === 'down') {
      if (asrEngine === 'web') {
        if (!voiceActive) {
          if (composer.hidden) {
            composing = true;
            composer.hidden = false;
            document.body.classList.add('is-composing');
            dock.classList.remove('is-visible');
            actor.setListening?.(true);
          }
          startWebVoice(asrAutoSend);
        }
      } else {
        startNativeVoice(true);
      }
    } else if (phase === 'up') {
      if (asrEngine === 'web') {
        if (voiceActive) stopVoice();
      } else if (nativeRecording) {
        finishNativeVoice(asrAutoSend);
      }
    }
  });
  await listen('chat-running', ({ payload }) => {
    if (payload.epoch < chatEpoch) return;
    chatEpoch = payload.epoch;
    chatRunning = payload.busy;
    motion.busy = chatRunning;
    clearAsk(false);
    if (chatRunning) {
      clearSpeech();
      startThinking();
    } else {
      restoreAmbientActivity();
    }
    setThinkingCloud(chatRunning && !voiceActive);
  });
  await listen('pet-command', e => {
    const { kind, value } = e.payload ?? {};
    if (kind === 'yield') { checkArea(true); } else if (kind === 'sleep') {
      sleep(Boolean(value));
    } else if (kind === 'thinking') {
      if (value === 'start') {
        motion.busy = true;
        startThinking();
        setThinkingCloud(true);
      } else {
        setThinkingCloud(false);
        motion.busy = false;
        restoreAmbientActivity();
      }
    } else if (kind === 'act' && typeof value === 'string') {
      if (!choosePosture(value)) action('wave');
    } else if (kind === 'say' && typeof value === 'string') {
      setThinkingCloud(false);
      motion.busy = false;
      if (motion.awake) actor.setActivity?.(basePose());
      speak(value);
    }
  });
} catch {}
