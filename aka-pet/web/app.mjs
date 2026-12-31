import {touchResponse,chooseAct,presentAlarm} from './life.mjs';
import { submitOnReturn } from './composer.mjs';
import { escapeSpot, readingClock } from './comfort.mjs';
import { poses, actionKey, allowsAction, dialogueLayer, restingMood, idleActPool } from './continuity.mjs';
import { Motion, reactions } from './motion.mjs';
import { desktopRenderer } from './renderer.mjs';
import { resolveLocale, strings } from './strings.mjs';
import { startDomI18n, translateText } from './i18n.mjs';
import { createInbox, calmDesktop, speechReceipt, afterPaint } from './inbox.mjs';
import { DEFAULT_MAX_CHARS, speechSequence, beatHoldMs, replyParts } from './speech.mjs';
import { loadUserStickers, getStickers, stickerButton, renderStickerFragment } from './stickers.mjs';

import { typeBeat } from './app/typing.mjs';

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
input.addEventListener('keydown', submitOnReturn);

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
  if (group === 'default') return '默认';
  if (group === 'custom') return '自定义';
  return group;
}

function renderEmojiPicker() {
  const panels = new Map();
  for (const item of getStickers()) {
    const key = item.group ?? 'custom';
    if (!panels.has(key)) {
      const panel = document.createElement('div');
      panel.className = 'emoji-grid';
      panels.set(key, panel);
    }
    panels.get(key).append(stickerButton(item, input, 'emoji-item', autoSizeInput));
  }
  emojiBtn.hidden = panels.size === 0;
  emojiPop.replaceChildren();
  const tabs = document.createElement('div');
  tabs.className = 'emoji-tabs';
  if (panels.size > 1) emojiPop.append(tabs);
  for (const [key, panel] of panels) {
    const tab = Object.assign(document.createElement('button'), {
      type: 'button', className: 'emoji-tab', textContent: emojiGroupLabel(key),
    });
    panel.hidden = tabs.childElementCount !== 0;
    tab.classList.toggle("is-active", !panel.hidden);
    tab.onclick = () => {
      for (const grid of panels.values()) grid.hidden = grid !== panel;
      for (const button of tabs.children) button.classList.toggle('is-active', button === tab);
    };
    tabs.append(tab);
    emojiPop.append(panel);
  }
}

async function refreshUserStickers() {
  try {
    loadUserStickers(await invoke('list_user_stickers'));
    renderEmojiPicker();
  } catch {}
}

function initEmojiPicker() {
  if (!emojiBtn || !emojiPop) return;
  renderEmojiPicker();
  emojiBtn.onclick = async () => {
    const show = emojiPop.hidden;
    if (show) await refreshUserStickers();
    setEmojiOpen(show);
    input.focus();
  };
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
const initialAffect = { valence: 0.22, arousal: 0.32, energy: 0.72, moodLabel: '平静温和' };
let fadeDelay = 1000;
let hoverTimer = null;
let leaveTimer = null;
let bubbleTimer = null;
let stopTyping = null;
let speechState = null, displaySerial = 0;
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
function glideToSpot(s, destX, destY) {
  const clampedX = Math.max(s.minX, Math.min(s.maxX, destX));
  if (Math.abs(clampedX - s.winX) < 14) {
    moveWindowAsync(clampedX, destY);
    return;
  }
  const facing = clampedX > s.winX ? 1 : -1;
  stopWalk(false);
  walker = {
    started: Math.floor(Date.now() / 1000),
    x: s.winX,
    railY: destY,
    targetX: clampedX,
    speed: 220,
    gait: 'run',
    facing,
  };
  actor.setLocomotion?.('run', facing);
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
      if(Math.abs(s.winX-old.dest)<4 && old.x>=s.minX && old.x<=s.maxX && old.y>=s.workY && old.y<=s.railY) glideToSpot(s, old.x, old.y);
      lastShift=now;
      return;
    }
    const spot=escapeSpot(s,manual);
    yieldToScreen(spot==='fullscreen');
    if(!spot || yieldScreen || bubbleHover || hoveringPetOrDock && !manual){obstructed=0;return;}
    if(!manual && (now-lastShift<15000 || ++obstructed<3))return;
    if(manual)shiftBack={x:s.winX,y:s.winY,dest:spot.x,until:now+30000};
    lastShift=now;obstructed=0;
    glideToSpot(s, spot.x, spot.y);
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

function stopWalk(record=true) {
  if (!walker) return;
  if (record && configured) invoke('record_walk', {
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

async function startTaskbarMove(target, gait = 'walk', owner = null, ambient = false) {
  const epoch = taskEpoch;
  if (avoidMode==='lock' || ragdoll || press || !allowed(owner ? 'task' : 'ambient','move')) return;
  const sp = await invoke('get_spatial_state').catch(() => null);
  if (!sp || !allowed(owner ? 'task' : 'ambient','move') || press || ragdoll || epoch !== taskEpoch || avoidMode === 'lock') return;
  if (owner !== (taskHold?.id ?? null) || (ambient && taskTransition)) return;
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
  if (!sp || !allowed('ambient','drop')) return;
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
    const fps = ragdoll || walker || motion.active || actor.animating || near ? 60 : motion.awake ? 24 : 12;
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

let affectState={...initialAffect}, personalActivity=null, lastAct=null, affectEpoch=0;
const messageFree=()=>!taskBusy() && !yieldScreen && !chatRunning && !walker && $('#bubble').hidden;
let idleActTimer = null;
let idleHoldTimer = null;
let ambientBrowserAct = null;
let pinned = null, transient = null, recentMood = null, moodAt = -Infinity;
let poseWrite = Promise.resolve();
const locks = () => ({ reserved:bedtimeActive, held:Boolean(taskHold || taskTransition) });
const allowed = (source, value) => allowsAction({awake:motion.awake,...locks()}, source, value);
const basePose = () => pinned || ambientBrowserAct || transient;
function pinPose(next) {
  if (pinned === next) return;
  pinned = next;
  const args = { activity: next || '', profile };
  poseWrite = poseWrite.then(() => invoke('stable_activity', args)).catch(() => {});
}
function choosePosture(value, source = 'task') {
  const key = actionKey(value);
  if (!allowed(source, key)) return false;
  if (key === 'sleep') { sleep(true); return true; }
  if (key === 'wake' || key === 'stand') {
    clearIdleHold();
    pinPose(null);
    if (!motion.awake) sleep(false, true, source === 'manual' && key === 'wake');
    actor.setActivity?.(null);
    return true;
  }
  if (!actor.setActivity?.(key) && !actor.perform?.(key, sleep)) return false;
  clearIdleHold();
  pinPose(poses.has(key) ? key : null);
  return true;
}

async function manualAction(value, move) {
  if (!allowed('manual', value)) {
    bubble('正在休息。请先发送 /act wake 起床，再切换动作。');
    return;
  }
  if (taskHold) await interruptActivity();
  if (taskHold || !allowed('manual', value)) {
    bubble('当前安排尚未解除，动作没有执行。');
    return;
  }
  if (move) return startTaskbarMove(move.target, move.gait);
  if (!choosePosture(value, 'manual')) bubble('? ' + value);
}
function startThinking() {
  if (allowed('ambient','ponder') && !basePose()) actor.setActivity?.('ponder');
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
  const suggestion=personalActivity && energy>=.35 && performance.now()-personalActivity.since<90000 ? personalActivity.pose:null;
  lastAct=chooseAct(idleActPool(affectState),lastAct,suggestion);
  return lastAct;
}

function scheduleIdleAct() {
  clearTimeout(idleActTimer);
  const energy=affectState.energy??.72;
  const delayMs = (18000 + Math.random()*18000)*(1.45-.65*energy);
  idleActTimer = setTimeout(() => {
    idleActTimer = null;
    if (
      allowed('ambient','idle') && !pinned && !motion.busy && !composing && !press && !ragdoll && !walker &&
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
          }, (act===personalActivity?.pose ? 14500 : 6500) + Math.random() * 4000);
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
    const epoch=++affectEpoch;
    const res = await invoke('get_frontier_state');
    if(epoch!==affectEpoch)return;
    if (res?.affect && typeof res.affect === 'object') {
      affectState = { ...affectState, ...res.affect };
      personalActivity = res.activity?.suggestionOnly && res.activity.pose ? {...res.activity,since:performance.now()} : null;
    }
  } catch {}
}

function scheduleRoam() {
  clearTimeout(roamTimer);
  roamTimer = null;
  if (roamMode === 'off') return;
  const arousal=affectState.arousal??.32;
  // Energy & arousal smoothly modulate autonomous roaming cadence
  const energyFactor = Math.max(0.55, Math.min(1.65, 1.65 - Number(affectState.energy ?? 0.7) * 0.75 - .35*arousal));
  const baseDelay = roamMode === 'free'
    ? (8000 + Math.random() * 10000)
    : (28000 + Math.random() * 27000);
  const delayMs = Math.round(baseDelay * energyFactor);
  roamTimer = setTimeout(async () => {
    roamTimer = null;
    if (roamMode === 'off') return;
    if (allowed('ambient','move') && !yieldScreen && !shiftBack && avoidMode!=='lock' && !basePose() && !ragdoll && !press && !composing && !walker && !motion.busy) {
      const sp = await invoke('get_spatial_state').catch(() => null);
      if (sp && !taskHold && !taskTransition && sp.altitude <= 6) {
        const span = Math.max(1, sp.maxX - sp.minX);
        const step = (0.14 + Math.random() * 0.28) * span;
        const dir = sp.rx < 0.22 ? 1 : sp.rx > 0.78 ? -1 : (Math.random() < 0.5 ? -1 : 1);
        const destFootX = Math.max(sp.minX + sp.winW / 2, Math.min(sp.maxX + sp.winW / 2, sp.footX + dir * step));
        const gait = roamMode === 'free' && Math.random() < 0.24 ? 'run' : 'walk';
        startTaskbarMove(destFootX, gait, null, true);
      }
    }
    scheduleRoam();
  }, delayMs);
}

let taskAck = {}, taskStartup = true, taskPolling = false, taskTransition = false, taskHold = null, taskEpoch = 0;
const taskRequest = action => invoke('life_settings',{action:'daily',value:JSON.stringify({...action,profile})});
const taskBusy = () => Boolean(motion.busy || composing || press || ragdoll || voiceActive || activeAsk || document.hidden);
async function checkTasks() {
  if (!profile || taskPolling) return;
  taskPolling = true;
  const epoch = taskEpoch;
  try {
    const sp = await invoke('get_spatial_state').catch(()=>null);
    if (epoch !== taskEpoch) return;
    const move = sp && !walker && ['left','center','right'].find((_,i)=>
      Math.abs(sp.winX-sp.minX-(sp.maxX-sp.minX)*[.14,.50,.86][i])<14);
    const available = messageFree() && motion.awake;
    const supportedPoses=['stand','sleep',...poses].filter(p=>actor.supportsPose(p));
    const pose = actor.observedPose ?? (!motion.awake ? 'sleep' : 'unknown');
    const r = await taskRequest({op:'pulse', holding:taskHold?.id, reserved:bedtimeActive, startup:taskStartup, awake:motion.awake, pose, supportedPoses,
      moving:Boolean(walker), move:move || null, available, busy:taskBusy(), ...taskAck});
    if (epoch !== taskEpoch || !r) return;
    taskStartup = false;
    taskAck = {};
    if (r.release && r.release === taskHold?.id) {
      if (taskHold.kind === 'move') stopWalk();
      else if (!bedtimeActive && taskHold.value === pose && r.hold?.value !== pose) choosePosture('stand');
    }
    taskTransition = Boolean(r.transition);
    taskHold = r.hold || null;
    if (taskBusy()) return;
    if (r.notice && messageFree() && motion.awake) {
      const shown=await showNotice(r.notice);
      if(epoch!==taskEpoch)return;
      if(shown)taskAck.noticeAck=r.noticeId;
    }
    const a = r.action;
    if (!a) return;
    taskAck = {...taskAck,ack:a.token,failed:true};
    if (a.kind === 'tell') {
      if (!$('#bubble').hidden || yieldScreen || !motion.awake) return;
      const shown=await showNotice(a.value);
      if(epoch===taskEpoch)taskAck.failed=!shown;
    } else if (a.kind === 'pose') {
      if (!allowed('task',a.value)) return;
      stopWalk();
      taskAck.failed = !choosePosture(a.value);
    } else if (a.kind === 'move') {
      await startTaskbarMove(a.value, 'walk', a.id);
      if (epoch === taskEpoch) taskAck.failed = !walker;
    }
  } catch {} finally { taskPolling = false; }
}

async function interruptActivity() {
  const hold = taskHold;
  if (!hold) return;
  const epoch = ++taskEpoch;
  try {
    await taskRequest({op:'tasks',control:hold.autonomous ? 'cancel' : 'pause',id:hold.id});
    if (epoch !== taskEpoch) return;
    if (hold.kind === 'move') stopWalk();
    else if (!bedtimeActive && actor.observedPose === hold.value) choosePosture('stand');
    taskHold = null;
  } catch { checkTasks(); }
}

async function controlTask(text) {
  const [,control,id] = text.trim().split(/\s+/);
  const epoch = ++taskEpoch;
  try {
    if (control === 'export' || control === 'csv') {
      if (!id) return bubble('请用 /tasks done 查看已完成的任务编号。');
      const saved = await taskRequest({op:'tasks',export:id,csv:control === 'csv'});
      if (epoch === taskEpoch) bubble('已保存并核对文件\n'+saved.path,{sticky:true});
      return;
    }
    const r = await taskRequest({op:'tasks',control:control === 'done' ? undefined : control,id});
    if (epoch !== taskEpoch) return;
    if (control && taskHold?.id === id && ['pause','cancel'].includes(control)) {
      if (taskHold.kind === 'move') stopWalk();
      else if (actor.observedPose === taskHold.value) choosePosture('stand');
      taskHold = null;
    }
    const labels = {done:'已完成',ready:'待执行',review:'待复查',running:'核验中',blocked:'受阻',asking:'等待确认',cancelled:'已取消',paused:'已暂停'};
    const rows = r.tasks.filter(p=>control === 'done' ? p.state === 'done' : id ? p.id===id : !['cancelled','done'].includes(p.state));
    bubble(rows.map(p=>p.goal+' '+(p.processing ? (p.state==='review'?'重新规划中':'思考中') : labels[p.state]||p.state)+' '+p.index+'/'+p.steps.length+
      '\n'+p.id+'\n'+(p.reason || p.steps[p.index]?.at || p.result || '')).join('\n') || '没有待执行的安排。',{sticky:true});
  } catch {
    bubble(control === 'csv' ? '导出失败，请核对任务编号和结果是否为等宽的 JSON 二维数组。'
      : control === 'export' ? '导出失败，请核对任务是否已完成并有分析结果，以及文档目录是否可写。'
      : '操作失败，请用 /tasks 核对任务编号和状态。');
  }
}

let profile = '', inboxTimer;
async function roomForMessage(){
  const area=await invoke('avoidance_area');
  return !!area && calmDesktop(area,escapeSpot(area)==='fullscreen');
}
const inbox = createInbox({
  storage:{getItem:key=>localStorage.getItem(key),setItem:(key,value)=>localStorage.setItem(key,value)},
  recheck:roomForMessage,
  request: (profile, ack, discard) => invoke('reflection_inbox', { profile, ack, discard }),
  available: () => !yieldScreen && configured && motion.awake && !motion.busy && !composing &&
    !press && !ragdoll && !voiceActive && !activeAsk && !chatRunning && !walker && $('#bubble').hidden && !document.hidden,
  show(reply) {
    return new Promise(resolve => speak(reply, false, resolve));
  },
});

function pollInbox() {
  inbox.poll().catch(err => console.warn('Inbox unavailable', err));
}

function applySettings(payload) {
  if (!payload) return;
  if (typeof payload.configured === 'boolean') configured = payload.configured;
  if (typeof payload.profile === 'string') {
    const changed = profile !== payload.profile;
    if (changed) {
      workStage='';
      stopWalk(false); stopRagdoll();
      affectEpoch++; affectState={...initialAffect}; personalActivity=null; lastAct=null;
      lastTouch={zone:'',count:0,at:0};
      clearSpeech(); clearAsk(false); $('#bubble').hidden=true;
      bedtimeActive=false;restSerial++;
      taskEpoch++; taskStartup=true; taskAck={}; taskHold=null; taskTransition=false;
      pinned = null;
      ambientBrowserAct = null;
      recentMood = null;
      clearIdleHold();
      actor.setActivity?.(null);
    }
    profile = payload.profile;
    if(changed && profile)syncAffectEmbodiment();
    if (poses.has(payload.activity)) pinned = payload.activity;
    if (changed && typeof payload.sleeping === 'boolean') sleep(payload.sleeping, false);
    inbox.select(profile);
    if (changed) pollInbox();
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
let restWrite = Promise.resolve(), pendingRest = 0;
async function checkBedtime(){
  if(checkingRest || pendingRest || !profile) return;
  const id=restSerial, current=profile;
  checkingRest=true;
  try{
    const result=await invoke('life_settings',{action:'daily',value:JSON.stringify({op:'bedtime'})});
    if(current!==profile || id!==restSerial || typeof result?.sleeping!=='boolean')return;
    bedtimeActive=Boolean(result.bedtimeActive);
    if(result.sleeping===motion.awake) sleep(result.sleeping,false);
  }catch{}finally{checkingRest=false;}
}
function sleep(value, notify = true, explicitWake = false) {
  const sleeping = !motion.awake;
  if (value === sleeping || (notify && bedtimeActive && !explicitWake)) return;
  if (notify) {restSerial++;if(!value) bedtimeActive=false;}
  if (value) {
    if (motion.held) motion.grab(false);
    press = null;
    stopRagdoll();
    stopWalk();
    clearIdleHold();
    if (notify) pinPose(null);
  }
  motion.sleep(value);
  // Publish the new posture before a task pulse can sample the previous frame.
  motion.integrate(0);
  actor.draw(motion.pose);
  if (!value) restoreAmbientActivity();
  if (!notify) return;
  const args = { sleeping:value, explicitWake, profile };
  pendingRest++;
  restWrite = restWrite.then(async () => {
    if (args.profile === profile) await invoke('sync_pet_state', args);
  }).catch(() => {
    if (args.profile === profile) bubble('休息状态未同步，正在重新核对。');
  }).finally(() => {
    pendingRest--;
    if (!pendingRest) checkBedtime();
  });
}

function action(kind) {
  if (allowed('ambient', kind)) motion.play(kind);
}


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

let alarmWarningProfile = null;
function startAlarmPolling() {
  clearInterval(alarmTimer);
  alarmTimer = setInterval(async () => {
    if (!configured || alarmChecking) return;
    alarmChecking = true;
    try {
      await presentAlarm(profile, p=>p===profile && messageFree(),
        (profile,ack)=>invoke('poll_alarms',{profile,ack}),
        label=>showNotice('提醒时间到啦：'+label),
        localStorage);
      if (messageFree()) alarmWarningProfile = null;
    } catch (error) {
      if (messageFree() && alarmWarningProfile !== profile &&
          ['invalid_alarm_file','alarm_read_failed','alarm_save_failed'].includes(String(error))) {
        alarmWarningProfile = profile;
        bubble(ui.alarmUnavailable);
      }
    } finally {
      alarmChecking = false;
    }
  }, 2500);
}

let workStage='';
function setThinkingCloud(active, label = '') {
  if(!active || !motion.busy)workStage='';
  const cloud = $('#think-cloud');
  const tag = $('#think-label');
  if (cloud) cloud.hidden = !active;
  if (tag) {
    const text = active && typeof label === 'string' ? label.trim() : '';
    if(active && /^[1-6]\/[2-6] · /.test(text))workStage=text;
    const stage=active?workStage:'';
    tag.classList.toggle('work-stage',Boolean(stage));
    tag.textContent=stage && text && stage!==text ? stage+'\n'+text : stage||text;
    tag.hidden=!tag.textContent;
  }
  if (active) {
    clearSpeech();
    clearAsk(false);
    $('#bubble').hidden = true;
  }
}

function clearSpeech() {
  displaySerial++;
  reading.set(0);
  clearTimeout(bubbleTimer);
  stopTyping?.();
  bubbleTimer = null;
  stopTyping = null;
  $('#bubble').removeAttribute('title');
  speechState?.receipt?.stop();
  speechState = null;
  $('#bubble').classList.remove('has-more');
}

function pauseReader(){reading.pause();clearTimeout(bubbleTimer);bubbleTimer=null;}
function scheduleBubbleHide(ms, speed = readingSpeed) {
  reading.set(ms*speed/100);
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

function renderReply(text, literal = false) {
  const el = $('#reply');
  if (!text) {
    el.textContent = '';
    return;
  }
  try {
    el.replaceChildren(literal ? text : renderStickerFragment(text));
  } catch (error) {
    if (!speechState?.receipt) throw error;
    clearSpeech();
    $('#bubble').hidden = true;
    return;
  }
}

function finishCurrentBeat() {
  if (!speechState) return;
  stopTyping?.();
  stopTyping = null;
  const beat = speechState.beats[speechState.index];
  speechState.done = true;
  renderReply(beat.text, beat.literal);
  if (!speechState) return;
  const state = speechState, index = state.index;
  state.receipt?.complete(index, () => speechState === state && state.index === index && replyVisible());
  const isLast = index >= state.beats.length - 1;
  if (beat.intervalMs) {
    scheduleBubbleHide(Math.max(200, beat.intervalMs - (performance.now() - state.started)), 100);
  } else scheduleBubbleHide(beatHoldMs(beat.text, isLast));
}

function playSpeechBeat(index) {
  if (!speechState || index >= speechState.beats.length) {
    clearSpeech();
    $('#bubble').hidden = true;
    return;
  }
  clearTimeout(bubbleTimer);
  stopTyping?.();
  bubbleTimer = null;
  stopTyping = null;

  reading.set(0);
  const beat = speechState.beats[index];
  speechState.index = index;
  speechState.started = performance.now();
  speechState.done = false;

  const total = speechState.beats.length;
  $('#bubble').classList.toggle('has-more', total > 1);

  const layer = dialogueLayer(motion.awake, basePose(), beat, locks());
  if (layer.sleep) choosePosture('sleep', 'dialogue');
  else if (layer.release) choosePosture('wake', 'dialogue');
  else if (layer.next && layer.next !== basePose()) choosePosture(layer.next, 'dialogue');
  if (layer.gesture) choosePosture(layer.gesture, 'dialogue');
  if (beat.explicitMood) { recentMood = beat.mood; moodAt = performance.now(); }
  if (motion.awake) motion.play(beat.mood, Math.min(6, 0.55 + beat.text.length * 0.085), Boolean(basePose() || taskHold || taskTransition));
  if (layer.move) startTaskbarMove(layer.move.target, layer.move.gait);

  $('#reply').textContent = '';
  $('#reply').scrollTop = 0;
  $('#bubble').hidden = !beat.text;

  if (!beat.text) {
    const timer = setTimeout(() => playSpeechBeat(index + 1), 450);
    stopTyping = () => clearTimeout(timer);
    return;
  }
  if (motion.reduced || (beat.literal && (beat.text.includes('\n') || beat.text.length > DEFAULT_MAX_CHARS))) {
    finishCurrentBeat();
    return;
  }

  stopTyping = typeBeat(beat, typingSpeed, renderReply, finishCurrentBeat);
}

function speak(rawText, literal = false, delivery = null) {
  setThinkingCloud(false);
  clearSpeech();
  clearAsk(false);
  const beats = speechSequence(rawText, {literal, readingSpeed, trackCues:true, initialMood:restingMood(affectState, recentMood, performance.now()-moodAt)});
  if (!beats.length || (delivery && !beats.some(beat => beat.text.trim()))) {
    delivery?.(false);
    $('#bubble').hidden = true;
    return;
  }
  speechState = { beats, index: 0, started: 0, done: false,
    receipt: delivery ? speechReceipt(beats,delivery) : null };
  playSpeechBeat(0);
}

function replyVisible() {
  return !$('#bubble').hidden && !document.hidden && !yieldScreen &&
    Boolean($('#reply').textContent.trim() || $('#reply').querySelector('img'));
}

function showNotice(text) {
  bubble(text);
  const serial = displaySerial;
  return afterPaint(()=>serial === displaySerial && replyVisible());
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
  actor.setListening?.(true);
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
  if (/^\/tasks(?:\s|$)/.test(text)) {
    input.value = '';
    fold();
    await controlTask(text);
    return;
  }
  if (text.startsWith('/act ')) {
    const name = text.slice(5).trim();
    input.value = '';
    bubble('');
    fold();
    await manualAction(name);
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
      await manualAction('move', {target,gait});
    } else {
      bubble('用法：/walk left|center|right|<x像素>');
    }
    return;
  }
  if (!configured) { bubble(ui.offline); return; }
  workStage='';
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
    const response = await invoke('chat', { text, images: imagesToSend.length ? imagesToSend : null, withReceipts: true });
    const result = response?.reply ?? response;
    if (serial !== chatSerial) return;
    if (motion.awake) actor.setActivity?.(basePose());
    const parts = replyParts(result, text);
    speak(parts.literal ? parts.text : result, parts.literal);
    if (Array.isArray(response?.taskReceipts)) {
      const ids = response.taskReceipts.map(r => r.id.slice(0, 8));
      $('#bubble').title = ids.length ? ui.taskReceipts + ' · ' + ids.join(', ') : ui.noTaskReceipts;
    }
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
  if (press || !zone || e.button !== 0 || !allowed('ambient','touch')) return;
  e.preventDefault();
  press = { id: e.pointerId, x: e.clientX, y: e.clientY, zone, moved: false };
  if (e.isTrusted) $('#actor').setPointerCapture(e.pointerId);
});

function track(x, y) {
  if (press && !press.moved && Math.hypot(press.x - x, press.y - y) > 5) {
    press.moved = true;lastShift=performance.now();shiftBack=null;
    stopWalk();
    stopRagdoll();
    motion.grab(true);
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
  const response=touchResponse(affectState,zone,lastTouch.count,Boolean(basePose()||motion.busy||!motion.awake));
  if(configured && response){
    affectEpoch++;
    affectState={...affectState,...response};
    invoke('nudge_affect', response).catch(()=>{});
  }
  if(lastTouch.count>4 || basePose())return;
  if (allowed('ambient','touch')) {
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
    setTimeout(pointer, hit !== previous ? 0 : press ? 12 : near ? 16 : document.hidden || !motion.awake ? 120 : 60);
  }
}

window.addEventListener('pagehide', () => {
  clearInterval(alarmTimer);
  inbox.select('');
  clearInterval(inboxTimer);
  clearSpeech();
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
scheduleIdleAct();
startAlarmPolling();
pointer();

try {
  await listen('scheduled-rest', ()=>checkBedtime());
  await listen('bedtime-changed',()=>checkBedtime());
  await checkBedtime();
  checkTasks();
  const taskTimer = setInterval(checkTasks,3000);
  window.addEventListener('pagehide',()=>clearInterval(taskTimer),{once:true});
  document.addEventListener('visibilitychange',()=>{if(!document.hidden)checkTasks()});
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
  await listen('settings-changed', e => { applySettings(e.payload); checkBedtime(); });
  inboxTimer = setInterval(pollInbox, 4000);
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
      if (allowed('ambient','browser') && !pinned && !press && !ragdoll && !idleHoldTimer) {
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
    if (act && allowed('ambient',act) && motion.awake && !basePose()) {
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
  await listen('pet-command', async e => {
    const { kind, value } = e.payload ?? {};
    if (kind === 'yield') { checkArea(true); } else if (kind === 'sleep') {
      await manualAction(value ? 'sleep' : 'wake');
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
      await manualAction(value);
    } else if (kind === 'say' && (typeof value === 'string' || (value?.literal === true && typeof value.text === 'string'))) {
      setThinkingCloud(false);
      motion.busy = false;
      if (motion.awake) actor.setActivity?.(basePose());
      if (typeof value === 'string') speak(value);
      else speak(value.text, true);
    }
  });
} catch {}
