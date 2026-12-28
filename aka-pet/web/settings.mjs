import { submitOnReturn } from './composer.mjs';
import { createCompanion } from './companion.mjs';
import { learningLabels } from './learning-strings.mjs';
import { listSeedPersonas } from './personas.mjs';
import { SUPPORTED_LANGS, resolveLocale } from './strings.mjs';
import { LANGUAGE_NATIVE_NAMES, startDomI18n, translateText } from './i18n.mjs';
import { loadUserStickers, getStickers, stickerButton, renderStickerFragment } from './stickers.mjs';
import { sanitizeSpeech } from './speech.mjs';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
let uiLang = resolveLocale(navigator.language);
let growthLabels = learningLabels(uiLang);
let domI18n = null;
const tr = text => translateText(uiLang, text);

const paneTitles = {
  chat: '对话',
  pet: '桌宠与外观',
  actions: '动作与表情',
  model: '模型与连接',
  memory: '记忆库',
  companion:'陪伴与成长',
  plans: '打算与自主',
  tools: '工具库',
  data: '人格与数据',
};

const whaleActions = [
  ['吃饭', 'meal-break'], ['吃点心', 'eat'], ['偷吃', 'sneak'], ['伸懒腰', 'stretch'],
  ['摇尾巴', 'tail-sway'], ['哼歌', 'hum'], ['玩令牌', 'token-game'],
];
// Only offer the built-in figure's own actions. Custom rigs keep their original vocabulary.
const whaleButtons = new Set([
  'stand', 'look', 'wave', 'dance', 'curtsy', 'browse-read', 'music-sway', 'ponder',
  'neutral', 'happy', 'wink', 'surprised', 'angry', 'sad', 'sleepy', 'thinking',
  'smug', 'pout', 'worried', 'flustered', 'scared', 'excited', 'confused',
  'jump', 'turn', 'sit', 'sleep', 'walk', 'run', 'bow', 'peek', 'lower-head',
  ...whaleActions.map(([, id]) => id),
]);
const actionGroups = [
  {
    title: '日常活动与互动',
    items: [
      ['结束当前姿态','stand'], ['发呆','look'], ['招手', 'wave'], ['静坐品茶', 'sip-tea'], ['摇扇', 'fan'], ['执扇掩笑', 'shy-fan'],
      ['起舞', 'dance'], ['冰花', 'frost'], ['喝茶', 'tea'], ['合手行礼', 'curtsy'],
      ['轻声鼓劲', 'gentle-cheer'], ['含笑期待', 'bright-expect'], ['轻轻挥别', 'gentle-wave'], ['刷短视频', 'scroll-phone'],
      ['逛社区', 'browse-forum'], ['看视频', 'watch-video'], ['敲字回复', 'type-comment'], ['写日记', 'write-diary'],
      ['写手账', 'jot-note'], ['捧册翻阅', 'browse-read'], ['随乐轻晃', 'music-sway'], ['举机拍照', 'take-photo'],
      ['探身看屏幕', 'peek-screen'], ['指尖轻点', 'gentle-tap'], ['托腮回想', 'ponder'], ['扫码付款', 'scan-pay'],
    ],
  },
  {
    title: '神态与情绪',
    items: [
      ['平静', 'neutral'], ['开心', 'happy'], ['温柔', 'gentle'], ['眨眼', 'wink'],
      ['喜欢', 'love'], ['害羞', 'shy'], ['惊讶', 'surprised'], ['生气', 'angry'],
      ['难过', 'sad'], ['犯困', 'sleepy'], ['思考', 'thinking'], ['专注', 'focus'],
      ['得意', 'smug'], ['嘟嘴', 'pout'], ['担心', 'worried'], ['认真', 'determined'],
      ['慌张', 'flustered'], ['害怕', 'scared'], ['期待', 'excited'], ['大哭', 'cry'],
      ['疑惑', 'confused'],
    ],
  },
  {
    title: '动作与姿态',
    items: [
      ['站好', 'stand'], ['跳', 'jump'], ['蹦', 'hop'], ['张望', 'look'],
      ['转身', 'turn'], ['点头', 'nod'], ['摇头', 'shake'], ['转圈', 'spin'],
      ['坐', 'sit'], ['睡觉', 'sleep'], ['晕', 'dizzy'], ['走走', 'walk'],
      ['跑', 'run'], ['行礼', 'bow'], ['发抖', 'shiver'], ['开心蹦', 'flap'],
      ['探头', 'peek'], ['手按胸口', 'hand-to-chest'], ['伸出双手', 'reach-out'], ['抬袖掩口', 'cover-mouth'],
      ['双手抬到脸旁', 'hands-to-cheeks'], ['抬手示意', 'palm-out'], ['抱手', 'fold-arms'], ['叉腰', 'hands-on-hips'],
      ['耸肩摊手', 'shrug'], ['垂头', 'lower-head'], ['移开视线', 'look-away'], ['轻叹', 'sigh'],
      ['收扇轻嗔', 'pout-stern'], ['摇扇轻叹', 'soft-sigh'], ['垂眼拢手', 'worried-soft'], ['微惊抬手', 'gentle-startle'],
    ],
  },
];

let currentPayload = null;
let currentPersona = '';

/* ---------- 界面语言与种子人格 ---------- */
function buildLanguageOptions(rawLanguage) {
  const select = $('#uiLanguageSelect');
  if (!select) return;
  const auto = document.createElement('option');
  auto.value = 'auto';
  auto.textContent = tr('自动（跟随系统）');
  const options = [auto];
  for (const code of SUPPORTED_LANGS) {
    const opt = document.createElement('option');
    opt.value = code;
    opt.textContent = LANGUAGE_NATIVE_NAMES[code] || code;
    options.push(opt);
  }
  select.replaceChildren(...options);
  select.value = SUPPORTED_LANGS.includes(rawLanguage) ? rawLanguage : 'auto';
  select.onchange = async () => {
    try {
      const payload = await invoke('update_settings', { patch: { uiLanguage: select.value } });
      if (payload) renderState(payload);
    } catch {}
  };
}

function renderSeedPersonas() {
  const box = $('#seedPersonaList');
  if (!box) return;
  const rows = listSeedPersonas(uiLang).map(seed => {
    const row = document.createElement('div');
    row.className = 'row';
    const main = document.createElement('div');
    main.className = 'row-main';
    const title = document.createElement('div');
    title.className = 'row-title';
    title.textContent = seed.name;
    const sub = document.createElement('div');
    sub.className = 'row-sub';
    sub.textContent = seed.summary;
    main.append(title, sub);
    const actions = document.createElement('div');
    actions.className = 'row-actions';
    const use = document.createElement('button');
    use.type = 'button';
    const active = currentPersona.trim() === seed.prompt.trim();
    use.className = active ? 'btn btn--prominent' : 'btn btn--tinted';
    use.textContent = tr(active ? '使用中' : '使用此人格');
    use.disabled = active;
    use.onclick = () => {
      openSheet({
        title: tr('切换为这套种子人格？'),
        desc: tr(`将把当前资料的 workspace/CONSTITUTION.md 替换为「${seed.name}」。保存后立即生效。`),
        confirmText: tr('确认切换'),
        onConfirm: async () => {
          await invoke('save_persona', { text: seed.prompt });
          await loadOverview();
        },
      });
    };
    actions.append(use);
    row.append(main, actions);
    return row;
  });
  box.replaceChildren(...rows);
}

/* ---------- 窗口拖动、缩放、最小化、最大化与关闭 ---------- */
function syncWindowMaximized(maximized) {
  const isMax = Boolean(maximized);
  $('#settingsWindow')?.classList.toggle('is-maximized', isMax);
  const btn = $('#maxWinBtn');
  if (btn) {
    const label = isMax ? tr('向下还原') : tr('最大化');
    btn.title = label;
    btn.setAttribute('aria-label', label);
    const iconMax = btn.querySelector('.icon-max');
    const iconRestore = btn.querySelector('.icon-restore');
    if (iconMax) iconMax.hidden = isMax;
    if (iconRestore) iconRestore.hidden = !isMax;
  }
}

document.addEventListener('pointerdown', e => {
  if (e.button !== 0) return;
  const resizeHandle = e.target.closest('[data-resize]');
  if (resizeHandle) {
    e.preventDefault();
    invoke('start_resize_settings', { direction: resizeHandle.dataset.resize }).catch(() => {});
    return;
  }
  if (e.target.closest('button,input,select,textarea,a')) return;
  if (e.target.closest('[data-drag]')) {
    invoke('drag_settings').catch(() => {});
  }
});

document.addEventListener('dblclick', e => {
  if (e.button !== 0) return;
  if (e.target.closest('button,input,select,textarea,a,[data-resize]')) return;
  if (e.target.closest('[data-drag]')) {
    invoke('toggle_maximize_settings').then(syncWindowMaximized).catch(() => {});
  }
});

$('#minWinBtn').onclick = () => invoke('minimize_settings').catch(() => {});
$('#maxWinBtn').onclick = () => invoke('toggle_maximize_settings').then(syncWindowMaximized).catch(() => {});
$('#closeWinBtn').onclick = () => invoke('close_settings').catch(() => {});
document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    if (!$('#sheetBackdrop').hidden) closeSheet();
    else invoke('close_settings').catch(() => {});
  }
});

/* ---------- 动作与表情 ---------- */
function renderActions(filter = '') {
  const q = filter.trim().toLowerCase();
  const root = $('#actionsContainer');
  root.innerHTML = '';
  const builtin = (currentPayload?.settings?.figureMode ?? 'dafeiyu') === 'dafeiyu';
  for (const group of actionGroups) {
    const items = builtin && group === actionGroups[0] ? [...whaleActions, ...group.items] : group.items;
    const matched = items.filter(([zh, id]) =>
      (!builtin || whaleButtons.has(id)) &&
      (!q || zh.includes(q) || translateText(uiLang, zh).toLowerCase().includes(q) || id.includes(q))
    );
    if (matched.length === 0) continue;
    const label = document.createElement('p');
    label.className = 'section-label';
    label.textContent = `${group.title}（${matched.length}）`;
    const grid = document.createElement('div');
    grid.className = 'action-grid';
    for (const [zh, id] of matched) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'act-chip';
      btn.innerHTML = `<span class="act-name"></span><span class="act-id"></span>`;
      btn.querySelector('.act-name').textContent = zh;
      btn.querySelector('.act-id').textContent = id;
      btn.onclick = () => invoke('pet_command', { kind: 'act', value: id }).catch(() => {});
      grid.append(btn);
    }
    root.append(label, grid);
  }
}
$('#actionSearch').oninput = e => renderActions(e.target.value);
renderActions();

/* ---------- 分页切换与记忆 ---------- */
const routineLabels = {
  chat: '回复消息', reflection: '自主思考', project: '个人项目', interaction: '桌面互动', rest: '休息模式', unobserved: '未观测时段',
  walk: '散步', run: '跑步', screen: '查看屏幕', terminal: '使用终端', recall: '查找记忆',
  notes: '整理记录', asking: '询问用户', browser: '浏览网页', desktop: '操作电脑',
};
let routineRequest = 0;
let routineOffset = 0;
const routineDay = $('#routineDay');
function todayLocal() {
  const now = new Date();
  return new Date(now.getTime() - now.getTimezoneOffset() * 60000).toISOString().slice(0, 10);
}
async function loadRoutine(offset = 0) {
  const request = ++routineRequest;
  const list = $('#routineRows');
  const day = routineDay.value || todayLocal();
  routineDay.value = day;
  routineDay.max = todayLocal();
  const stamp = t => t.slice(0, 10) === day ? t.slice(11) : t;
  $('#routinePager').hidden = true;
  list.replaceChildren();
  try {
    const { intervals, more } = await invoke('get_routine', { day, offset });
    if (request !== routineRequest) return;
    routineOffset = offset;
    for (const item of intervals) {
      const row = document.createElement('div');
      row.className = 'row';
      const label = document.createElement('span');
      label.className = 'row-title';
      label.textContent = routineLabels[item.activity] || item.activity;
      const time = document.createElement('time');
      time.textContent = stamp(item.start) + ' – ' + (item.end ? stamp(item.end) : tr('至今'));
      row.append(label, time);
      list.append(row);
    }
    if (!intervals.length) list.innerHTML = '<div class="row">这一天还没有活动记录</div>';
    list.scrollTop = 0;
    $('#routinePager').hidden = !more && !offset;
    $('#routinePrev').disabled = !offset;
    $('#routineNext').disabled = !more;
  } catch {
    if (request === routineRequest) list.innerHTML = '<div class="row">作息记录读取失败，请刷新重试</div>';
  }
}
routineDay.onchange = () => loadRoutine();
$('#routineToday').onclick = () => { routineDay.value = todayLocal(); loadRoutine(); };
$('#routineRefresh').onclick = () => loadRoutine();
$('#routinePrev').onclick = () => loadRoutine(Math.max(0, routineOffset - 50));
$('#routineNext').onclick = () => loadRoutine(routineOffset + 50);

function switchPane(id, persist = true) {
  const target = paneTitles[id] ? id : 'pet';
  $$('.sidebar-item').forEach(b => {
    if (b.dataset.pane === target) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
  $$('.pane').forEach(p => { p.hidden = p.id !== `pane-${target}`; });
  $('#paneTitle').textContent = paneTitles[target];
  if (persist) {
    invoke('update_settings', { patch: { lastPane: target } }).catch(() => {});
  }
  if (target === 'companion') companion.load();
  if (target === 'chat') loadChatHistory();
  if (target === 'data') loadCatalog();
  if (target === 'memory') loadMemories($('#memorySearch').value);
  if (target === 'plans' || target === 'data') loadOverview();
  if (target === 'plans') { loadDaily(); loadFrontierJournal(); loadRoutine(); }
}

$$('.sidebar-item').forEach(btn => {
  btn.onclick = () => switchPane(btn.dataset.pane, true);
});

/* ---------- 渲染公共状态 ---------- */
function renderState(payload) {
  if (currentPayload && currentPayload.profile !== payload.profile) {
    companion.clear();
    toggleHistory(false);
    routineRequest++;
    $('#routineRows').replaceChildren();
    $('#historyForm').reset();
    $('#chatLog').replaceChildren();
    closeSheet();
    $('#memoryList').replaceChildren();
    $('#sheetBody').replaceChildren();
    $('#unfinished').replaceChildren();
    $('#catalogRows').replaceChildren();
    $('#catalogQuery').value = '';
    catalogPage = 0;
    catalogTerm = '';
    dailyEpoch++;
    for(const key of ['postHosts','postInterests','postMuted','relationText','relationScene','relationPerspective']) $('#'+key).value='';
    for(const key of ['postList','relationList','scheduleAdvice','dailyStatus']) $('#'+key).replaceChildren();
    $('#autoRhythm').checked=$('#capturePosts').checked=false;
  }
  const previousFigure = currentPayload?.settings?.figureMode;
  currentPayload = payload;
  if (previousFigure !== payload.settings.figureMode) renderActions($('#actionSearch').value);
  const s = payload.settings;
  const rawLanguage = typeof s.uiLanguage === 'string' ? s.uiLanguage : 'auto';
  if (domI18n && rawLanguage !== domI18n.raw) {
    domI18n.setLanguage(rawLanguage);
    uiLang = domI18n.locale;
    growthLabels = learningLabels(uiLang);
    updateCompanionLanguage();
    renderActions($('#actionSearch').value);
    if (!$('#pane-plans').hidden) loadOverview();
  }
  buildLanguageOptions(rawLanguage);
  $('#readingSpeed').value=String(s.readingSpeed||100);
  $('#typingSpeed').value=String(s.typingSpeed||100);
  $('#avoidMode').value=s.avoidMode||'off';
  $('#sleepSwitch').setAttribute('aria-checked', String(Boolean(payload.sleeping)));

  const figMode = s.figureMode || 'dafeiyu';
  $$('[data-figure-mode]').forEach(b =>
    b.setAttribute('aria-pressed', String(b.dataset.figureMode === figMode))
  );
  const roamMode = s.roamMode || 'calm';
  $$('[data-roam-mode]').forEach(b =>
    b.setAttribute('aria-pressed', String(b.dataset.roamMode === roamMode))
  );
  renderCustomFigures(figMode);
  $$('[data-dock-mode]').forEach(b =>
    b.setAttribute('aria-pressed', String(b.dataset.dockMode === s.dockMode))
  );
  $$('[data-dock-pos]').forEach(b =>
    b.setAttribute('aria-pressed', String(b.dataset.dockPos === s.dockPos))
  );
  $('#fadeDelaySelect').value = String(s.fadeDelay);
  $('#scaleSlider').value = String(s.scale);
  $('#scaleValue').textContent = `${s.scale}%`;
  const op = Math.max(60, Math.min(100, Number(s.panelOpacity) || 86));
  $('#opacitySlider').value = String(op);
  $('#opacityValue').textContent = `${op}%`;
  document.documentElement.style.setProperty('--panel-alpha', String(op / 100));
  $('#topSwitch').setAttribute('aria-checked', String(Boolean(s.alwaysOnTop)));
  $('#posSwitch').setAttribute('aria-checked', String(Boolean(s.rememberPos)));
  if ($('#browserSwitch')) $('#browserSwitch').setAttribute('aria-checked', String(Boolean(s.allowBrowser)));
  if ($('#screenViewSwitch')) $('#screenViewSwitch').setAttribute('aria-checked', String(Boolean(s.allowScreenView)));
  if ($('#cuaSwitch')) $('#cuaSwitch').setAttribute('aria-checked', String(Boolean(s.allowCua)));
  if ($('#terminalSwitch')) $('#terminalSwitch').setAttribute('aria-checked', String(Boolean(s.allowTerminal)));

  $('#profileInput').value = payload.profile || s.profile || '';
  $('#urlInput').value = payload.url || s.modelUrl || '';
  $('#modelInput').value = payload.model || s.modelName || '';
  if ($('#visionUrlInput')) $('#visionUrlInput').value = s.visionUrl || '';
  if ($('#visionModelInput')) $('#visionModelInput').value = s.visionModel || '';
  $('#promptInput').value = s.systemPrompt || '';
  $('#rememberKeySwitch').setAttribute('aria-checked', String(Boolean(s.rememberKey)));
  $('#keyInput').placeholder = payload.hasKey ? '已保存密钥，留空则沿用' : '输入 API 密钥（本地免鉴权可留空）';
  if ($('#visionKeyInput')) {
    $('#visionKeyInput').placeholder = payload.hasVisionKey
      ? '已保存多模态密钥，留空则沿用'
      : '输入多模态 API 密钥（同地址留空可复用主密钥）';
  }
  if ($('#asrEngineSelect')) {
    const eng = s.asrEngine || 'web';
    $('#asrEngineSelect').value = eng;
    syncAsrRows(eng);
  }
  if ($('#asrHotkeySelect')) $('#asrHotkeySelect').value = s.asrHotkey || '';
  if ($('#asrAutoSendSwitch')) $('#asrAutoSendSwitch').setAttribute('aria-checked', String(s.asrAutoSend !== false));
  if ($('#asrLangSelect')) $('#asrLangSelect').value = s.asrLanguage || 'auto';
  if ($('#asrUrlInput')) $('#asrUrlInput').value = s.asrUrl || '';
  if ($('#asrModelInput')) $('#asrModelInput').value = s.asrModel || '';
  if ($('#asrSherpaBinInput')) $('#asrSherpaBinInput').value = s.asrSherpaBin || '';
  if ($('#asrSherpaDirInput')) $('#asrSherpaDirInput').value = s.asrSherpaModelDir || '';
  if ($('#asrKeyInput')) {
    $('#asrKeyInput').placeholder = payload.hasAsrKey
      ? '已保存转写密钥，留空则沿用'
      : '输入转写 API 密钥（本机服务可留空）';
  }

  const pill = $('#connStatus');
  if (payload.configured) {
    pill.classList.remove('is-offline');
    $('#connStatusText').textContent = `已连接 · ${payload.model || '模型'}`;
  } else {
    pill.classList.add('is-offline');
    $('#connStatusText').textContent = '离线模式';
  }

  const autoSec = Number(payload.autonomySeconds || 0);
  $('#autoSwitch').setAttribute('aria-checked', String(autoSec > 0));
  if (autoSec > 0) {
    const opt = [...$('#autoSecondsSelect').options].find(o => Number(o.value) === autoSec);
    if (opt) $('#autoSecondsSelect').value = String(autoSec);
  }
}

/* ---------- 1. 桌宠与外观 ---------- */
$('#sleepSwitch').onclick = () => {
  const next = $('#sleepSwitch').getAttribute('aria-checked') !== 'true';
  $('#sleepSwitch').setAttribute('aria-checked', String(next));
  invoke('pet_command', { kind: 'sleep', value: next }).catch(() => {});
};

let customFiguresCache = [];

async function refreshCustomFigures(activeMode) {
  try {
    customFiguresCache = await invoke('list_custom_figures');
  } catch {
    customFiguresCache = [];
  }
  renderCustomFigures(activeMode ?? currentPayload?.settings?.figureMode ?? 'dafeiyu');
}

function renderCustomFigures(activeMode) {
  const box = $('#customFiguresGroup');
  if (!box) return;
  if (!customFiguresCache.length) {
    box.hidden = true;
    box.innerHTML = '';
    return;
  }
  box.hidden = false;
  box.innerHTML = '';
  for (const item of customFiguresCache) {
    const isActive = activeMode === item.mode;
    const row = document.createElement('div');
    row.className = 'row';
    const main = document.createElement('div');
    main.className = 'row-main';
    const title = document.createElement('div');
    title.className = 'row-title';
    title.textContent = item.name || item.id;
    const sub = document.createElement('div');
    sub.className = 'row-sub';
    sub.textContent = item.kind === 'live2d' ? '已导入 Live2D 模型' : '已导入图片 / GIF 形象';
    main.append(title, sub);

    const actions = document.createElement('div');
    actions.className = 'row-actions';
    const useBtn = document.createElement('button');
    useBtn.type = 'button';
    useBtn.className = isActive ? 'btn btn--prominent' : 'btn btn--tinted';
    useBtn.textContent = isActive ? '使用中' : '切换';
    useBtn.onclick = () => {
      invoke('update_settings', { patch: { figureMode: item.mode } })
        .then(renderState)
        .catch(() => {});
    };
    const delBtn = document.createElement('button');
    delBtn.type = 'button';
    delBtn.className = 'btn btn--destructive';
    delBtn.textContent = '删除';
    delBtn.onclick = () => {
      invoke('delete_custom_figure', { id: item.id })
        .then(payload => {
          renderState(payload);
          refreshCustomFigures(payload.settings?.figureMode);
        })
        .catch(() => {});
    };
    actions.append(useBtn, delBtn);
    row.append(main, actions);
    box.append(row);
  }
}

function readAsDataURL(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ''));
    reader.onerror = () => reject(new Error('读取文件失败'));
    reader.readAsDataURL(file);
  });
}

function readAsText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ''));
    reader.onerror = () => reject(new Error('读取文本失败'));
    reader.readAsText(file);
  });
}

$$('[data-roam-mode]').forEach(btn => {
  btn.onclick = () => {
    invoke('update_settings', { patch: { roamMode: btn.dataset.roamMode } })
      .then(renderState)
      .catch(() => {});
  };
});

$$('[data-figure-mode]').forEach(btn => {
  btn.onclick = () => {
    invoke('update_settings', { patch: { figureMode: btn.dataset.figureMode } })
      .then(renderState)
      .catch(() => {});
  };
});

$('#importImageBtn').onclick = () => $('#importImageInput').click();
$('#importImageInput').onchange = async e => {
  const file = e.target.files?.[0];
  e.target.value = '';
  if (!file) return;
  const status = $('#importFigureStatus');
  status.textContent = `正在导入「${file.name}」…`;
  try {
    const dataUrl = await readAsDataURL(file);
    const name = file.name.replace(/\.[^.]+$/, '');
    const res = await invoke('import_custom_image', { name, dataUrl });
    await refreshCustomFigures(res.payload?.settings?.figureMode);
    if (res.payload) renderState(res.payload);
    status.textContent = `已导入并切换为「${name}」`;
  } catch (err) {
    status.textContent = `导入失败：${err}`;
  }
};

$('#importLive2dBtn').onclick = () => $('#importLive2dInput').click();
$('#importLive2dInput').onchange = async e => {
  const files = [...(e.target.files || [])];
  e.target.value = '';
  if (!files.length) return;
  const status = $('#importFigureStatus');
  const model3File = files.find(f => f.name.toLowerCase().endsWith('.model3.json'));
  const rigJsonFile = files.find(f => f.name.toLowerCase().endsWith('.rig.json'));
  const rigBinFile = files.find(f => f.name.toLowerCase().endsWith('.rig.bin'));
  const atlasFile = files.find(f => /\.(png|webp)$/i.test(f.name) && /texture|atlas/i.test(f.webkitRelativePath || f.name))
    || files.find(f => /\.(png|webp)$/i.test(f.name));
  if (!model3File || !rigJsonFile || !rigBinFile || !atlasFile) {
    status.textContent = '未找到完整的 Live2D 运行时文件（需包含 .model3.json、.rig.json、.rig.bin 与贴图 PNG）';
    return;
  }
  const folderName = (files[0].webkitRelativePath || model3File.name).split('/')[0] || '自定义 Live2D';
  status.textContent = `正在导入 Live2D「${folderName}」…`;
  try {
    const [model3Json, rigJson, rigBinDataUrl, atlasDataUrl] = await Promise.all([
      readAsText(model3File),
      readAsText(rigJsonFile),
      readAsDataURL(rigBinFile),
      readAsDataURL(atlasFile),
    ]);
    const rigBinB64 = rigBinDataUrl.replace(/^data:[^;]+;base64,/, '');
    const res = await invoke('import_custom_live2d', {
      name: folderName,
      model3Json,
      rigJson,
      rigBinB64,
      atlasDataUrl,
    });
    await refreshCustomFigures(res.payload?.settings?.figureMode);
    if (res.payload) renderState(res.payload);
    status.textContent = `已导入并切换为 Live2D「${folderName}」`;
  } catch (err) {
    status.textContent = `导入失败：${err}`;
  }
};

refreshCustomFigures();

$$('[data-dock-mode]').forEach(btn => {
  btn.onclick = () => {
    invoke('update_settings', { patch: { dockMode: btn.dataset.dockMode } })
      .then(renderState)
      .catch(() => {});
  };
});

$$('[data-dock-pos]').forEach(btn => {
  btn.onclick = () => {
    invoke('update_settings', { patch: { dockPos: btn.dataset.dockPos } })
      .then(renderState)
      .catch(() => {});
  };
});

$('#fadeDelaySelect').onchange = e => {
  invoke('update_settings', { patch: { fadeDelay: Number(e.target.value) } })
    .then(renderState)
    .catch(() => {});
};

$('#scaleSlider').oninput = e => {
  const val = Number(e.target.value);
  $('#scaleValue').textContent = `${val}%`;
  invoke('update_settings', { patch: { scale: val } }).catch(() => {});
};

$('#opacitySlider').oninput = e => {
  const val = Number(e.target.value);
  $('#opacityValue').textContent = `${val}%`;
  document.documentElement.style.setProperty('--panel-alpha', String(val / 100));
};
$('#opacitySlider').onchange = e => {
  const val = Number(e.target.value);
  invoke('update_settings', { patch: { panelOpacity: val } }).catch(() => {});
};

$('#topSwitch').onclick = () => {
  const next = $('#topSwitch').getAttribute('aria-checked') !== 'true';
  invoke('update_settings', { patch: { alwaysOnTop: next } })
    .then(renderState)
    .catch(() => {});
};
if ($('#toggleBrowserWinBtn')) {
  const btn = $('#toggleBrowserWinBtn');
  const syncLabel = visible => {
    btn.dataset.visible = visible ? 'true' : 'false';
    btn.textContent = visible ? '收起窗口' : '展开窗口';
  };
  invoke('get_browser_visible').then(syncLabel).catch(() => {});
  btn.onclick = async () => {
    const next = btn.dataset.visible !== 'true';
    try {
      const res = await invoke('set_browser_visible', { visible: next });
      syncLabel(Boolean(res?.visible));
    } catch {}
  };
}

for (const [id, key] of [
  ['#browserSwitch', 'allowBrowser'],
  ['#screenViewSwitch', 'allowScreenView'],
  ['#cuaSwitch', 'allowCua'],
  ['#terminalSwitch', 'allowTerminal'],
]) {
  const el = $(id);
  if (!el) continue;
  el.onclick = () => {
    const next = el.getAttribute('aria-checked') !== 'true';
    invoke('update_settings', { patch: { [key]: next } })
      .then(renderState)
      .catch(() => {});
  };
}

$('#posSwitch').onclick = () => {
  const next = $('#posSwitch').getAttribute('aria-checked') !== 'true';
  invoke('update_settings', { patch: { rememberPos: next } })
    .then(renderState)
    .catch(() => {});
};

$('#quitPetBtn').onclick = () => openSheet({
  title: '退出桌宠？',
  desc: '退出时会保存当前窗口位置并安全关闭本地核心进程。',
  confirmText: '退出',
  destructive: true,
  onConfirm: () => invoke('quit').catch(() => {}),
});

/* ---------- 3. 模型与连接 ---------- */
$('#rememberKeySwitch').onclick = () => {
  const next = $('#rememberKeySwitch').getAttribute('aria-checked') !== 'true';
  $('#rememberKeySwitch').setAttribute('aria-checked', String(next));
};

function setFeedback(text) { $('#modelFeedback').textContent = text; }

function syncAsrRows(engine) {
  $$('.asr-api-row').forEach(r => { r.hidden = engine !== 'api'; });
  $$('.asr-sherpa-row').forEach(r => { r.hidden = engine !== 'sherpa'; });
}
if ($('#asrEngineSelect')) {
  $('#asrEngineSelect').onchange = e => syncAsrRows(e.target.value);
}
if ($('#asrAutoSendSwitch')) {
  $('#asrAutoSendSwitch').onclick = () => {
    const next = $('#asrAutoSendSwitch').getAttribute('aria-checked') !== 'true';
    $('#asrAutoSendSwitch').setAttribute('aria-checked', String(next));
  };
}
if ($('#checkAsrBtn')) {
  $('#checkAsrBtn').onclick = async () => {
    const fb = $('#asrFeedback');
    $('#checkAsrBtn').disabled = true;
    fb.textContent = '正在检测语音引擎…';
    try {
      const res = await invoke('check_asr_engine', {
        engine: $('#asrEngineSelect').value,
        language: $('#asrLangSelect').value,
        url: $('#asrUrlInput')?.value.trim() || '',
        model: $('#asrModelInput')?.value.trim() || '',
        apiKey: $('#asrKeyInput')?.value || '',
        sherpaBin: $('#asrSherpaBinInput')?.value.trim() || '',
        sherpaModelDir: $('#asrSherpaDirInput')?.value.trim() || '',
      });
      fb.textContent = res.ok ? (res.detail || '语音引擎已就绪') : `检测未通过：${res.error || '配置不完整'}`;
    } catch (err) {
      fb.textContent = `检测失败：${err}`;
    } finally {
      $('#checkAsrBtn').disabled = false;
    }
  };
}
if ($('#saveAsrBtn')) {
  $('#saveAsrBtn').onclick = async () => {
    const fb = $('#asrFeedback');
    $('#saveAsrBtn').disabled = true;
    fb.textContent = '正在保存语音配置…';
    try {
      const payload = await invoke('save_asr_config', {
        engine: $('#asrEngineSelect').value,
        hotkey: $('#asrHotkeySelect').value,
        autoSend: $('#asrAutoSendSwitch').getAttribute('aria-checked') === 'true',
        language: $('#asrLangSelect').value,
        url: $('#asrUrlInput')?.value.trim() || '',
        model: $('#asrModelInput')?.value.trim() || '',
        apiKey: $('#asrKeyInput')?.value || '',
        sherpaBin: $('#asrSherpaBinInput')?.value.trim() || '',
        sherpaModelDir: $('#asrSherpaDirInput')?.value.trim() || '',
      });
      if ($('#asrKeyInput')) $('#asrKeyInput').value = '';
      renderState(payload);
      fb.textContent = '语音配置已保存并立即生效';
    } catch (err) {
      fb.textContent = `保存失败：${err}`;
    } finally {
      $('#saveAsrBtn').disabled = false;
    }
  };
}

$('#testConnBtn').onclick = async () => {
  const url = $('#urlInput').value.trim();
  const model = $('#modelInput').value.trim();
  const apiKey = $('#keyInput').value;
  const profile = $('#profileInput').value.trim();
  $('#testConnBtn').disabled = true;
  setFeedback('正在校验配置…');
  try {
    const res = await invoke('test_model_config', { url, model, apiKey, profile });
    setFeedback(`校验通过 · 资料 ${res.profile}（${res.elapsedMs}ms）`);
  } catch (err) {
    setFeedback(`连接校验失败：${err}`);
  } finally {
    $('#testConnBtn').disabled = false;
  }
};

async function commitModelConfig({
  url, model, apiKey, visionUrl, visionModel, visionKey, rememberKey, systemPrompt, profile,
}) {
  $('#saveConnBtn').disabled = true;
  setFeedback('正在连接…');
  try {
    const payload = await invoke('save_model_config', {
      url, model, apiKey, visionUrl, visionModel, visionKey, rememberKey, systemPrompt, profile,
    });
    $('#keyInput').value = '';
    if ($('#visionKeyInput')) $('#visionKeyInput').value = '';
    renderState(payload);
    setFeedback(`已保存并连接 · 资料 ${payload.profile}`);
  } catch (err) {
    setFeedback(`保存失败：${err}`);
  } finally {
    $('#saveConnBtn').disabled = false;
  }
}

$('#saveConnBtn').onclick = async () => {
  const url = $('#urlInput').value.trim();
  const model = $('#modelInput').value.trim();
  const apiKey = $('#keyInput').value;
  const visionUrl = $('#visionUrlInput')?.value.trim() || '';
  const visionModel = $('#visionModelInput')?.value.trim() || '';
  const visionKey = $('#visionKeyInput')?.value || '';
  const rememberKey = $('#rememberKeySwitch').getAttribute('aria-checked') === 'true';
  const systemPrompt = $('#promptInput').value;
  const profile = $('#profileInput').value.trim();
  const prevUrl = currentPayload?.url || '';
  const prevProfile = currentPayload?.profile || '';
  const cfgArgs = { url, model, apiKey, visionUrl, visionModel, visionKey, rememberKey, systemPrompt, profile };
  if (prevUrl && url && prevUrl !== url && profile && profile === prevProfile) {
    openSheet({
      title: '确认切换模型服务？',
      desc: `切换后，资料「${profile}」的人格、记忆摘要、近期对话和按需查到的聊天片段（含 Coop）会发送给新服务地址（${url}）。如需隔离，请先修改资料身份名称。`,
      confirmText: '确认并连接',
      onConfirm: () => commitModelConfig(cfgArgs),
    });
    return;
  }
  await commitModelConfig(cfgArgs);
};

/* ---------- 4. 记忆库 ---------- */
async function loadMemories(query = '') {
  if (!currentPayload?.configured) {
    $('#memoryOffline').hidden = false;
    $('#memoryContent').hidden = true;
    return;
  }
  $('#memoryOffline').hidden = false;
  $('#memoryOffline').hidden = true;
  $('#memoryContent').hidden = false;
  const list = $('#memoryList');
  list.innerHTML = `<div class="row"><div class="row-sub">正在检索…</div></div>`;
  try {
    const profile = currentPayload.profile;
    const res = await invoke('recall_memories', { query });
    if (currentPayload?.profile !== profile) return;
    const rows = Array.isArray(res.memories) ? res.memories : [];
    list.innerHTML = '';
    if (rows.length === 0) {
      list.innerHTML = `<div class="row"><div class="row-sub">没有找到匹配的记忆记录</div></div>`;
      return;
    }
    for (const item of rows) {
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = `
        <div class="row-main">
          <div class="row-title"></div>
          <div class="row-sub"></div>
        </div>
        <div class="row-actions">
          <button class="btn btn--tinted" type="button">纠正</button>
          <button class="btn btn--destructive" type="button">撤回</button>
        </div>`;
      const summary = item.summary || item.text || '';
      row.querySelector('.row-title').dataset.i18nSkip = '';
      row.querySelector('.row-title').textContent = summary;
      const meta = [`ID: ${item.id ?? '—'}`];
      if (item.occurredAt || item.date) meta.push(item.occurredAt || item.date);
      if (item.verification) meta.push(item.verification);
      if (item.kind) meta.push(item.kind);
      row.querySelector('.row-sub').textContent = meta.join(' · ');
      const [correctBtn, forgetBtn] = row.querySelectorAll('button');
      addEvidence(row.querySelector('.row-main'), item.source);
      const versions = document.createElement('button');
      versions.className = 'btn btn--secondary';
      versions.textContent = '修正记录';
      versions.onclick = () => chooseVersion('versions', String(item.id), async text => {
        await invoke('remember_memory', { text, supersedes:String(item.id) });
        await loadMemories($('#memorySearch').value);
      });
      row.querySelector('.row-main').append(versions);
      correctBtn.onclick = () => {
        openSheet({
          title: '纠正这条记忆',
          desc: `原记忆（${item.id}）将退出检索，并写入你的新表述。`,
          bodyHtml: `<textarea class="textarea-field" id="correctEditor" style="min-height:96px"></textarea>`,
          confirmText: '保存纠正',
          onConfirm: async () => {
            const text = $('#correctEditor').value.trim();
            if (!text) return;
            await invoke('remember_memory', { text, supersedes: String(item.id) });
            await loadMemories($('#memorySearch').value);
          },
        });
        $('#correctEditor').value = summary;
      };
      forgetBtn.onclick = () => openSheet({
        title: '撤回这条记忆？',
        desc: `记忆「${summary}」将退出后续检索（原始记录仍保留在本地）。`,
        confirmText: '撤回记忆',
        destructive: true,
        onConfirm: async () => {
          await invoke('forget_memory', { id: String(item.id) });
          await loadMemories($('#memorySearch').value);
        },
      });
      list.append(row);
    }
    const notes = Array.isArray(res.notes) ? res.notes : [];
    const noteList = $('#noteList');
    noteList.hidden = notes.length === 0;
    noteList.replaceChildren(...notes.slice(0, 10).map(n => {
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = '<div class="row-main"><div class="row-title"></div><div class="row-sub"></div></div>';
      row.querySelector('.row-title').textContent = `${n.path ?? 'note'}${n.line ? '#' + n.line : ''}`;
      const info = [n.date || tr('无日期'), n.dateBasis || n.kind || 'note'].filter(Boolean);
      row.querySelector('.row-sub').textContent = info.join(' · ');
      return row;
    }));
  } catch (err) {
    list.innerHTML = `<div class="row"><div class="row-sub">检索失败：${err}</div></div>`;
  }
}

$('#searchMemoryBtn').onclick = () => loadMemories($('#memorySearch').value);
$('#memorySearch').addEventListener('keydown', e => {
  if (e.key === 'Enter') loadMemories($('#memorySearch').value);
});
$('#addMemoryBtn').onclick = async () => {
  const text = $('#newMemoryInput').value.trim();
  if (!text) return;
  $('#addMemoryBtn').disabled = true;
  try {
    await invoke('remember_memory', { text, supersedes: null });
    $('#newMemoryInput').value = '';
    await loadMemories($('#memorySearch').value);
  } finally {
    $('#addMemoryBtn').disabled = false;
  }
};

/* ---------- 5 & 6. 打算、自主思考、人格与数据 ---------- */
async function loadOverview() {
  const online = Boolean(currentPayload?.configured);
  $('#plansOffline').hidden = online;
  $('#plansContent').hidden = !online;
  $('#dataOffline').hidden = online;
  $('#dataContent').hidden = !online;
  if (!online) return;

  try {
    const data = await invoke('get_memory_overview');
    if (currentPayload?.profile !== data.profile) return;
    const p = data.policy;
    $('#shareSwitch').disabled = !p;
    $('#shareSwitch').setAttribute('aria-checked', String(Boolean(p?.sharing)));
    const words = growthLabels;
    $('#autoPolicy').textContent = p
      ? `${words.persist} · ${words.limit} ${p.dailyBudget} · ${words.quiet} ${p.quietFrom}–${p.quietUntil}`
      : '';
    const items = (data.learning ?? []).filter(i => i.phase !== 'inactive');
    $('#learningSection').hidden = !items.length;
    $('#learningTitle').textContent = words.title;
    $('#learningList').replaceChildren(...items.slice(0, 10).map(item => {
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = '<div class="row-main"><div class="row-title"></div><div class="row-sub"></div></div>';
      row.querySelector('.row-title').textContent = item.text;
      row.querySelector('.row-sub').textContent = [words[item.category], words[item.phase],
        words.sources + ' ' + item.evidence.length].join(' · ');
      return row;
    }));
    currentPersona = data.persona || '';
    renderSeedPersonas();
    $('#personaStat').textContent = `已加载 · ${currentPersona.length.toLocaleString()} / 4,096 字符`;
    $('#profileHeader').textContent = `本地资料 · ${data.profile || 'default'}`;
    $('#statDocs').textContent = String(data.documents ?? 0);
    $('#statRev').textContent = String(data.revision ?? 0);
    $('#dataDirText').textContent = data.dataDir || 'local-data';

    const plans = Array.isArray(data.intentions) ? data.intentions : [];
    const activeCount = plans.filter(p => p.status === 'active').length;
    $('#statPlans').textContent = String(activeCount);
    const list = $('#plansList');
    list.innerHTML = '';
    const visible = plans.filter(p => p.status === 'active' || p.status === 'paused');
    if (visible.length === 0) {
      list.innerHTML = `<div class="row"><div class="row-sub">暂无进行中的打算</div></div>`;
    } else {
      for (const plan of visible) {
        const row = document.createElement('div');
        row.className = 'row';
        const isPaused = plan.status === 'paused';
        row.innerHTML = `
          <div class="row-main">
            <div class="row-title"></div>
            <div class="row-sub"></div>
          </div>
          <div class="row-actions">
            <button class="btn btn--secondary" type="button"></button>
            <button class="btn btn--tinted" type="button">完成</button>
            <button class="btn btn--destructive" type="button">放弃</button>
          </div>`;
        row.querySelector('.row-title').textContent = plan.text || plan.summary || plan.id;
        row.querySelector('.row-sub').textContent = `打算 ${plan.id} · ${isPaused ? '已暂停' : '进行中'}`;
        const [toggleBtn, doneBtn, dropBtn] = row.querySelectorAll('button');
        toggleBtn.textContent = isPaused ? '恢复' : '暂停';
        toggleBtn.onclick = async () => {
          await invoke('update_plan', { id: plan.id, status: isPaused ? 'active' : 'paused' });
          await loadOverview();
        };
        doneBtn.onclick = async () => {
          await invoke('update_plan', { id: plan.id, status: 'done' });
          await loadOverview();
        };
        dropBtn.onclick = async () => {
          await invoke('update_plan', { id: plan.id, status: 'dropped' });
          await loadOverview();
        };
        list.append(row);
      }
    }
  } catch {}
}

$('#thinkNowBtn').onclick = async () => {
  $('#thinkNowBtn').disabled = true;
  try {
    await invoke('trigger_think');
    await loadOverview();
    await loadFrontierJournal();
  } finally {
    $('#thinkNowBtn').disabled = false;
  }
};

$('#autoSwitch').onclick = async () => {
  const next = $('#autoSwitch').getAttribute('aria-checked') !== 'true';
  const seconds = next ? Number($('#autoSecondsSelect').value) : 0;
  try {
    await invoke('set_autonomy', { seconds });
    $('#autoSwitch').setAttribute('aria-checked', String(next));
  } catch { $('#autoPolicy').textContent='未保存，请检查连接。'; }
};

$('#autoSecondsSelect').onchange = async e => {
  if ($('#autoSwitch').getAttribute('aria-checked') === 'true') {
    try {await invoke('set_autonomy', { seconds: Number(e.target.value) });} catch { $('#autoPolicy').textContent='未保存，请检查连接。'; }
  }
};

$('#addPlanBtn').onclick = async () => {
  const text = $('#newPlanInput').value.trim();
  if (!text) return;
  $('#addPlanBtn').disabled = true;
  try {
    await invoke('add_plan', { text, kind: 'personal' });
    $('#newPlanInput').value = '';
    await loadOverview();
  } finally {
    $('#addPlanBtn').disabled = false;
  }
};

const lifeSetting = (action, value = null) => invoke('life_settings', { action, value });
$('#shareSwitch').onclick = async event => {
  const button = event.currentTarget;
  button.disabled = true;
  try {
    const policy = await lifeSetting('sharing', String(button.getAttribute('aria-checked') !== 'true'));
    button.setAttribute('aria-checked', String(policy.sharing));
  } catch { $('#autoPolicy').textContent = '未保存，请检查连接。'; }
  finally { button.disabled = false; }
};
async function chooseVersion(action, id, save) {
  const profile = currentPayload.profile;
  const persona = action === 'personas';
  const restore = action === 'list';
  const title = restore ? '恢复到新资料目录' : persona ? '人格历史版本' : '记忆修正记录';
  let rows;
  try { rows = await lifeSetting(action, id); }
  catch { return openSheet({ title, desc:'未能读取记录，请重新加载。' }); }
  if (profile !== currentPayload.profile) return;
  if (!rows.length) return openSheet({ title, desc:'暂无历史版本。' });
  openSheet({ title,
    desc:restore ? '保留当前记忆事件、撤回记录和自主状态。恢复不会切换或覆盖当前资料。' : '所选内容将保存为新版本，原记录仍会保留。',
    bodyHtml:'<select id="versionChoice" class="select-field" aria-label="选择版本" style="max-width:100%"></select><div id="versionPreview" class="history-text" style="max-height:30vh;overflow:auto"></div>',
    confirmText:restore ? '生成新档' : '恢复所选版本',
    onConfirm:async () => {
      if (profile !== currentPayload.profile) throw new Error('profile_changed');
      const row = rows[$('#versionChoice').selectedIndex];
      await save(restore ? row : persona ? row.text : row.summary);
    },
  });
  const select = $('#versionChoice');
  rows.forEach((row,i) => select.add(new Option(restore ? row : (i === 0 && !persona ? '当前 · ' : '') + new Date(row.at).toLocaleString(), String(i))));
  let sequence=0;
  const preview = async () => {
    const row = rows[select.selectedIndex];
    if(restore){
      const request=++sequence, text=$('#versionPreview'), ok=$('#sheetConfirm');
      ok.disabled=true;
      text.textContent='正在校验备份…';
      try{
        const x=await lifeSetting('preview',row);
        if(request!==sequence||select!==$('#versionChoice')||currentPayload.profile!==profile)return;
        const counts=b=>'消息 '+b.messages+' 条 · 成长 '+b.growth+' 项 · 关系 '+b.relations+' 项 · 订阅笔记 '+b.notes+' 条 · 未完成任务 '+b.tasks+' 项';
        text.textContent='Memory 文档 '+x.documents+' 份\n'+(x.full?'备份时　'+counts(x)+'\n当前　'+counts(x.current)+'\n'+(x.alarms?'含闹钟。':'')+'恢复沿用当前撤回、明确修正和订阅设置与笔记。':'旧版仅包含 Memory，不含聊天、成长和作息。');
        ok.disabled=false;
      }catch{if(request===sequence)text.textContent='校验失败，请检查备份文件是否配对、完整且来自当前档案。';}
      return;
    }
    $('#versionPreview').textContent = restore ? '' : persona ? row.text : row.summary;
    $('#sheetConfirm').disabled = !restore && !persona && select.selectedIndex === 0;
  };
  select.onchange = preview;
  preview();
}
$('#personaVersionsBtn').onclick = () => chooseVersion('personas', null, async text => {
  await invoke('save_persona', { text });
  await loadOverview();
});
$('#snapshotBtn').onclick = async event => {
  const button = event.currentTarget;
  button.disabled = true;
  try { $('#backupStatus').textContent = tr('已校验') + ' · memory-snapshots/' + (await lifeSetting('snapshot')).name; }
  catch { $('#backupStatus').textContent = '备份失败，请检查资料是否为空及磁盘空间。'; }
  finally { button.disabled = false; }
};
$('#restoreBtn').onclick = () => chooseVersion('list', null, async name => {
  $('#backupStatus').textContent = tr('已恢复至') + ' ' + (await lifeSetting('restore', name)).directory;
});

$('#editPersonaBtn').onclick = () => {
  openSheet({
    title: '编辑人格正文',
    desc: '将更新当前资料目录中的 workspace/CONSTITUTION.md（上限 4,096 字符）。',
    bodyHtml: `<textarea class="textarea-field" id="personaEditor" maxlength="4096" style="min-height:150px"></textarea>`,
    confirmText: '保存人格',
    onConfirm: async () => {
      const text = $('#personaEditor').value;
      await invoke('save_persona', { text });
      await loadOverview();
    },
  });
  $('#personaEditor').value = currentPersona;
};

$('#openDirBtn').onclick = () => invoke('open_data_dir').catch(() => {});

$('#clearHistoryBtn').onclick = async () => {
  const profile=currentPayload.profile;
  let revision;
  try{({revision}=await invoke('get_chat_history'));}catch{return openSheet({title:'无法读取对话',desc:'请连接服务后重试。'});}
  if(profile!==currentPayload.profile)return;
  openSheet({
    title:'清空当前对话历史？',
    desc:'将删除聊天记录、未完成任务、成长偏好、共同回忆和从对话学到的关系。保留长期 Memory、手动关系、打算、归档及已有备份。',
    bodyHtml:'<label><input id="saveBeforeClear" type="checkbox" checked> 先保存含聊天原文的明文备份，备份失败时取消清空</label>',
    confirmText:'清空历史',destructive:true,
    onConfirm:async()=>{
      if(profile!==currentPayload.profile)throw Error('profile_changed');
      const result=await invoke('clear_history',{profile,revision,backup:$('#saveBeforeClear').checked});
      if(result.backup)$('#backupStatus').textContent='已保存清空前备份 · '+result.backup;
      toggleHistory(false);
      $('#chatLog').replaceChildren();
      loadCompanion();loadDaily();
    },
  });
};

/* ---------- 0. 面板内对话与历史 ---------- */
function stripPerceptionBlocks(raw) {
  let out = String(raw || '');
  const tagRe = /\[(?:空间与体感感知|屏幕位置|体感|状态)(?::|：|\s)/;
  while (true) {
    const m = tagRe.exec(out);
    if (!m) break;
    const start = m.index;
    let depth = 0;
    let end = out.length;
    for (let i = start; i < out.length; i++) {
      const ch = out[i];
      if (ch === '[') depth++;
      else if (ch === ']') {
        depth--;
        if (depth === 0) {
          end = i + 1;
          break;
        }
      }
    }
    out = out.slice(0, start) + out.slice(end);
  }
  return out;
}

function cleanUserText(raw) {
  return stripPerceptionBlocks(raw).trim();
}

function isPerceptionText(raw) {
  const s = String(raw || '').trim();
  if (!s) return false;
  return /^The user picked up and released (?:Ayaka|Aka) on the desktop\./i.test(s)
    || stripPerceptionBlocks(s).trim() === '';
}

function formatPerceptionNote(raw) {
  const s = String(raw || '').trim();
  let body = stripPerceptionBlocks(s)
    .replace(/React briefly and naturally in the user's language\.?/gi, '')
    .replace(/^The user picked up and released (?:Ayaka|Aka) on the desktop\.\s*Force level:\s*[^.]*\.\s*/i, '')
    .replace(/^The user picked up and released (?:Ayaka|Aka) on the desktop\.?\s*/i, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (!body) {
    body = /^The user picked up and released (?:Ayaka|Aka)/i.test(s) ? tr('拎起并放下了桌宠') : tr('触发桌面感知');
  }
  if (/^(?:触发感知|桌面感知)/.test(body)) return body;
  return `${tr('触发感知')} · ${body}`;
}

function appendChatNote(text, { kind = 'perception', detail = '' } = {}) {
  const log = $('#chatLog');
  if (!log) return null;
  const empty = log.querySelector('.chat-empty');
  if (empty) empty.remove();
  const note = document.createElement('div');
  note.className = `chat-note is-${kind}`;
  if (detail) note.title = detail;
  const dot = document.createElement('span');
  dot.className = 'chat-note-dot';
  dot.setAttribute('aria-hidden', 'true');
  const label = document.createElement('span');
  label.className = 'chat-note-text';
  label.textContent = text;
  note.append(dot, label);
  log.append(note);
  log.scrollTop = log.scrollHeight;
  return note;
}

function cleanReplyText(raw) {
  return sanitizeSpeech(String(raw || ''))
    .replace(/\[(?:blush|joy|curious|calm|sad|wave|hop|twirl|act:[^\]]+|move:[^\]]+|run:[^\]]+)\]\s*/gi, '')
    .trim();
}

function appendChatBubble(role, text, pending = false) {
  const log = $('#chatLog');
  if (!log) return null;
  const empty = log.querySelector('.chat-empty');
  if (empty) empty.remove();
  const row = document.createElement('div');
  row.className = `chat-row ${role === 'user' ? 'is-user' : 'is-bot'}`;
  const who = document.createElement('div');
  who.className = 'chat-who';
  who.textContent = role === 'user' ? tr('你') : tr('桌宠');
  const msg = document.createElement('div');
  msg.className = 'chat-msg';
  if (!pending) msg.dataset.i18nSkip = '';
  msg.replaceChildren(renderStickerFragment(text));
  if (pending) msg.style.opacity = '0.72';
  row.append(who, msg);
  log.append(row);
  log.scrollTop = log.scrollHeight;
  return row;
}

let historyRequest = 0;
function toggleHistory(open) {
  historyRequest++;
  $('#historyPanel').hidden = !open;
  $('#chatLog').hidden = open;
  $('.chat-compose-wrap').hidden = open;
  $('#historyToggle').textContent = open ? '返回对话' : '查找聊天记录';
  $('#historyToggle').setAttribute('aria-expanded', String(open));
  $('#historyResults').replaceChildren();
}
function historyLine(parent, text, cls = 'row-sub') {
  const line = document.createElement('div');
  line.className = cls;
  if (cls === 'history-text') line.dataset.i18nSkip = '';
  line.textContent = text;
  parent.append(line);
}
function historyLabel(source, role, ts) {
  return [source === 'coop' ? 'Coop' : 'Aka', tr(role === 'user' ? '你' : role === 'desktop' ? '桌面观察' : '桌宠'),
    ts ? ts.replace('T', ' ') : tr('时间未知')].join(' · ');
}
function addEvidence(parent, source) {
  const id = source?.messageId || (source?.type === 'aka.turn' && source.role === 'user' && source.id ? 'aka:' + source.id : null);
  const legacy = source?.origin === 'coop' && Number.isSafeInteger(source.cursor) && source.quote;
  if (!id && !legacy && !source?.quote) return historyLine(parent, '未关联聊天原话');
  const origin = source.origin || 'aka';
  historyLine(parent, historyLabel(origin, source.role, source.occurredAt));
  if (source.quote) historyLine(parent, source.quote, 'history-text');
  else historyLine(parent, '根据对话推断，未摘录原话');
  if (!id && !legacy) return;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn btn--tinted';
  btn.textContent = '查看原话';
  btn.onclick = () => {
    switchPane('chat');
    toggleHistory(true);
    $('#historyForm').reset();
    $('#historySource').value = origin;
    $('#historyDate').value = source.occurredAt?.slice(0, 10) || '';
    showHistory({ source:origin, role:source.role, ...(id ? { id } : { cursor:source.cursor, query:source.quote }) }, source);
  };
  parent.append(btn);
}
async function showHistory(filter, evidence) {
  const seq = ++historyRequest;
  const results = $('#historyResults');
  results.textContent = '查询中…';
  const newer = $('#historyNewer'), older = $('#historyOlder');
  newer.disabled = older.disabled = true;
  $('#historyPage').textContent = '';
  try {
    const { messages, nextOffset } = await invoke('search_history', { filter });
    if (seq !== historyRequest) return;
    results.replaceChildren();
    if (evidence && (messages.length !== 1 || (evidence.quote && !messages[0].text.includes(evidence.quote)))) {
      return historyLine(results, '无法唯一核对原话，记录可能已清空或归档不完整。');
    }
    if (!messages.length) return historyLine(results, '没有找到匹配的聊天记录');
    for (const m of messages) {
      const article = document.createElement('article');
      historyLine(article, historyLabel(m.source, m.role, m.ts));
      historyLine(article, m.text, 'history-text');
      if (m.images) historyLine(article, tr('图片数量') + ' · ' + m.images);
      results.append(article);
    }
    results.scrollTop = 0;
    const offset = filter.offset || 0;
    $('#historyPage').textContent = evidence ? '记忆来源' : (offset + 1) + ' – ' + (offset + messages.length);
    newer.disabled = !offset;
    older.disabled = nextOffset == null;
    newer.onclick = () => showHistory({ ...filter, offset:Math.max(0, offset - 25) });
    older.onclick = () => showHistory({ ...filter, offset:nextOffset });
  } catch (err) {
    if (seq === historyRequest) results.textContent = String(err).includes('archive_') ?
      '当前资料没有可用的 Coop 归档。' : '无法查询聊天记录，请检查连接和筛选条件。';
  }
}
$('#historyForm').onsubmit = event => {
  event.preventDefault();
  const day = $('#historyDate').value;
  showHistory({ source:$('#historySource').value, query:$('#historyQuery').value,
    role:$('#historyRole').value || undefined, ...(day ? { since:day, until:day } : {}) });
};
$('#historyToggle').onclick = () => {
  const open = $('#historyPanel').hidden;
  toggleHistory(open);
  if (open) $('#historyForm').requestSubmit();
  else loadChatHistory();
};

async function loadChatHistory() {
  loadUnfinished();
  const configured = Boolean(currentPayload?.configured);
  $('#chatOffline').hidden = configured;
  $('#chatShell').hidden = !configured;
  if (!configured) return;
  const log = $('#chatLog');
  try {
    const profile = currentPayload.profile;
    const res = await invoke('get_chat_history');
    if (currentPayload?.profile !== profile) return;
    const turns = Array.isArray(res?.turns) ? res.turns : [];
    log.innerHTML = '';
    const paused = Array.isArray(res?.paused) ? res.paused : [];
    if (!turns.length && !paused.length) {
      log.innerHTML = '<div class="chat-empty">还没有历史对话，在下方输入一句和桌宠打个招呼吧。</div>';
      return;
    }
    for (const turn of turns) {
      const src = turn.source || 'user';
      const rawText = String(turn.text || '');
      const r = cleanReplyText(turn.reply);
      if (src === 'desktop' || isPerceptionText(rawText)) {
        appendChatNote(formatPerceptionNote(rawText), { kind: 'perception', detail: rawText });
      } else if (src === 'reflection') {
        if (r) appendChatNote('自主思考', { kind: 'reflection' });
      } else {
        const u = cleanUserText(rawText);
        if (u) appendChatBubble('user', u);
      }
      if (r) appendChatBubble('bot', r);
    }
    for (const item of paused) appendChatBubble('user', item.text);
    if (paused.length) appendChatNote('已暂停，可继续补充或换个话题。', { kind: 'reflection' });
    log.scrollTop = log.scrollHeight;
  } catch {
    log.innerHTML = '<div class="chat-empty">无法读取历史对话，请确认模型已连接。</div>';
  }
}

function resizeChatInput() {
  const el = $('#chatInput');
  if (!el) return;
  el.style.height = 'auto';
  el.style.height = `${Math.min(el.scrollHeight, 120)}px`;
}

async function syncChatStickers() {
  try {
    loadUserStickers(await invoke('list_user_stickers'));
  } catch {}
}

async function ensureChatStickers() {
  const grid = $('#chatStickerGrid');
  if (!grid) return;
  await syncChatStickers();
  const inserted = () => {
    resizeChatInput();
    closeChatStickerTray();
  };
  grid.replaceChildren(...getStickers().map(item =>
    stickerButton(item, $('#chatInput'), 'chat-sticker-item', inserted)));
}

function closeChatStickerTray() {
  const tray = $('#chatStickerTray');
  const btn = $('#chatStickerBtn');
  if (tray) tray.hidden = true;
  if (btn) btn.setAttribute('aria-expanded', 'false');
}

$('#chatStickerBtn').onclick = async e => {
  e.stopPropagation();
  const tray = $('#chatStickerTray');
  const btn = $('#chatStickerBtn');
  if (!tray) return;
  const opening = tray.hidden;
  if (opening) {
    await ensureChatStickers();
    tray.hidden = false;
    btn?.setAttribute('aria-expanded', 'true');
  } else {
    closeChatStickerTray();
  }
};

document.addEventListener('click', e => {
  const tray = $('#chatStickerTray');
  if (!tray || tray.hidden) return;
  if (!tray.contains(e.target) && e.target !== $('#chatStickerBtn') && !$('#chatStickerBtn')?.contains(e.target)) {
    closeChatStickerTray();
  }
});

// Preload custom stickers so chat history renders them immediately
syncChatStickers();

$('#chatInput').addEventListener('input', resizeChatInput);
$('#chatInput').addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    closeChatStickerTray();
    return;
  }
  submitOnReturn(e);
});

let pendingChats = 0;
let chatEpoch = 0;
$('#chatPauseBtn').onclick = () => invoke('pause_chat').catch(() => appendChatBubble('bot', tr('暂停失败，请重试。')));

$('#chatForm').onsubmit = async e => {
  e.preventDefault();
  const input = $('#chatInput');
  const text = input.value.trim();
  if (!text) return;

  if (!$('#unfinished').hidden && ['继续','接着说','继续上次的对话'].includes(text)) {
    $('#unfinished button')?.click();
    input.value='';
    return;
  }
  if (text.startsWith('/act ')) {
    const act = text.slice(5).trim();
    input.value = '';
    resizeChatInput();
    if (act) {
      appendChatBubble('user', text);
      await invoke('pet_command', { kind: 'act', value: act }).catch(() => {});
      appendChatBubble('bot', tr(`已触发动作：${act}`));
    }
    return;
  }

  if (!currentPayload?.configured) return;
  input.value = '';
  resizeChatInput();
  pendingChats++;
  input.focus();
  appendChatBubble('user', text);
  const waitingRow = appendChatBubble('bot', '正在思考…', true);

  try {
    const reply = await invoke('chat', { text });
    if (waitingRow) waitingRow.remove();
    const cleaned = cleanReplyText(reply) || '…';
    appendChatBubble('bot', cleaned);
    await invoke('pet_command', { kind: 'say', value: reply }).catch(() => {});
  } catch (err) {
    if (waitingRow) waitingRow.remove();
    if (String(err) === 'interrupted') return;
    if (String(err) === 'paused') { appendChatNote(tr('已暂停'), { kind: 'reflection' }); return; }
    if (String(err) === 'user_takeover') { appendChatBubble('bot', tr('已暂停电脑操作。')); return; }
    appendChatBubble('bot', tr(`发送失败：${err}`));
    if (!input.value) {
      input.value = text;
      resizeChatInput();
    }
  } finally {
    pendingChats--;
  }
};

/* ---------- Sheet 弹窗 ---------- */
function openSheet({ title, desc, bodyHtml = '', confirmText = '确定', destructive = false, onConfirm }) {
  $('#sheetTitle').textContent = title;
  $('#sheetDesc').textContent = desc;
  $('#sheetBody').innerHTML = bodyHtml;
  const ok = $('#sheetConfirm');
  ok.disabled = false;
  ok.textContent = confirmText;
  ok.className = destructive ? 'btn btn--destructive' : 'btn btn--prominent';
  ok.onclick = async () => {
    ok.disabled = true;
    try {
      await onConfirm?.();
      closeSheet();
    } catch (err) {
      $('#sheetDesc').textContent = String(err).includes('snapshot_untrusted')
        ? '无法核对快照来源或内容，已停止恢复。请选择本资料生成且未被更改的快照。'
        : '操作未完成，请检查资料、连接或备份完整性。';
    } finally {
      ok.disabled = false;
    }
  };
  $('#sheetBackdrop').hidden = false;
}
function closeSheet() { $('#sheetBackdrop').hidden = true; }
$('#sheetCancel').onclick = closeSheet;

function escHtml(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function renderFrontierList(el, heading, items, mapItem) {
  if (!el) return;
  if (!items.length) {
    el.innerHTML = `<div class="row"><div class="row-main"><div class="row-title">${escHtml(heading)}</div><div class="row-sub">暂无记录</div></div></div>`;
    return;
  }
  el.innerHTML = '';
  for (const item of items) {
    const info = mapItem(item);
    const row = document.createElement('div');
    row.className = 'row';
    row.innerHTML = `<div class="row-main"><div class="row-title">${escHtml(info.title)}</div><div class="row-sub">${escHtml(info.sub)}</div></div>`;
    if (info.id) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'btn btn--secondary';
      btn.textContent = '彻底遗忘';
      btn.onclick = async () => {
        btn.disabled = true;
        try {
          await invoke('forget_frontier_item', { id: info.id });
          await loadFrontierJournal();
        } finally {
          btn.disabled = false;
        }
      };
      row.append(btn);
    }
    el.append(row);
  }
}

async function loadFrontierJournal() {
  if (!currentPayload?.configured) return;
  try {
    const data = await invoke('get_frontier_state');
    const a = data?.affect ?? {};
    const vPct = Math.round(((Number(a.valence) || 0) + 1) * 50);
    const ePct = Math.round((Number(a.energy) || 0.7) * 100);
    const arPct = Math.round((Number(a.arousal) || 0.3) * 100);
    if ($('#frontierMoodTitle')) {
      $('#frontierMoodTitle').textContent = `当下心境：${a.moodLabel || '平静温和'}（愉悦 ${vPct}% · 精力 ${ePct}% · 唤醒 ${arPct}%）`;
    }
    if ($('#frontierFocusSub')) {
      const focus = a.currentFocus ? `正在惦记：${a.currentFocus}` : '当前没有特别挂念的小事';
      const blocked = data?.proactiveBlockedNow ? ` · 免打扰生效中（${data.proactiveBlockedNow}）` : '';
      $('#frontierFocusSub').textContent = `${focus}${blocked}`;
    }

    const boundaries = (data?.boundaries || []).filter(b => b.active && !b.supersededBy);
    renderFrontierList($('#frontierBoundariesList'), '主动联系与情境边界', boundaries, b => {
      const win = b.timeWindow ? ` ${b.timeWindow.from}-${b.timeWindow.until}` : '';
      const range = (b.validFrom || b.validUntil) ? ` [${b.validFrom || ''} ~ ${b.validUntil || ''}]` : '';
      return { id: b.id, title: `边界 · ${b.topic}`, sub: `${b.rule}${range}${win}` };
    });

    const selfBox = $('#frontierSelfList');
    if (selfBox) {
      const sm = data?.selfModel || {};
      const items = [
        ...(sm.interests || []).filter(i => i.phase !== 'dropped').map(i => ({
          id: i.id,
          title: `兴趣 · ${i.topic}（${i.phase}）`,
          sub: i.note || '持续探索中',
        })),
        ...(sm.aesthetics || []).map(t => ({
          id: t.id,
          title: `审美 · ${t.topic}`,
          sub: t.statement,
        })),
        ...(sm.opinions || []).map(t => ({
          id: t.id,
          title: `观点 · ${t.topic}`,
          sub: t.statement,
        })),
      ];
      renderFrontierList(selfBox, '连续自我（兴趣 / 审美 / 独立观点）', items, x => x);
      const diary = sm.diary || [];
      if (diary.length > 0) {
        const dRow = document.createElement('div');
        dRow.className = 'row';
        const det = document.createElement('details');
        det.style.width = '100%';
        const sum = document.createElement('summary');
        sum.className = 'row-sub';
        sum.style.cursor = 'pointer';
        sum.textContent = `私密小日记（共 ${diary.length} 篇，默认收起，点击查看）`;
        det.append(sum);
        for (const d of diary.slice(-5).reverse()) {
          const p = document.createElement('div');
          p.className = 'row-sub';
          p.style.marginTop = '6px';
          p.textContent = `[${d.date}${d.mood ? ` · ${d.mood}` : ''}] ${d.text}`;
          det.append(p);
        }
        dRow.append(det);
        selfBox.append(dRow);
      }
    }

    const lessons = (data?.lessons || []).filter(l => l.certainty !== 'retracted');
    renderFrontierList($('#frontierLessonsList'), '经验教训与反例修正', lessons, l => {
      const ce = l.counterexamples?.length ? ` · 反例 ${l.counterexamples.length} 条` : '';
      return { id: l.id, title: `经验（${l.certainty}）· ${l.situation}`, sub: `${l.insight}${ce}` };
    });

    const allProjects = data?.projects || [];
    const projects = allProjects.filter(p => ['active','paused'].includes(p.status))
      .concat(allProjects.filter(p => p.status === 'done').sort((a,b) => Date.parse(b.updatedAt)-Date.parse(a.updatedAt)).slice(0, 8));
    renderFrontierList($('#frontierProjectsList'), '跨天个人小项目', projects, p => ({
      id: p.id,
      title: `项目（${tr(({active:"进行中",paused:"已暂停",done:"已完成"})[p.status])}）· ${p.title}`,
      sub: [p.updatedAt && new Date(p.updatedAt).toLocaleString(), p.progressNotes?.at(-1) || p.motivation,
        p.status !== 'done' && p.nextStep && tr(`下一步：${p.nextStep}`)].filter(Boolean).join(' · '),
    }));
  } catch {}
}

if ($('#consolidateFrontierBtn')) {
  $('#consolidateFrontierBtn').onclick = async () => {
    const btn = $('#consolidateFrontierBtn');
    btn.disabled = true;
    try {
      await invoke('consolidate_frontier');
      await loadFrontierJournal();
    } finally {
      btn.disabled = false;
    }
  };
}

/* ---------- 初始化与事件同步 ---------- */
const companion=createCompanion($('#pane-companion'), action=>lifeSetting('daily',JSON.stringify({...action,companion:true})),openSheet);
function updateCompanionLanguage(){
  paneTitles.companion=$('#companionTitle').textContent=companion.language(uiLang);
  if(!$('#pane-companion').hidden){$('#paneTitle').textContent=paneTitles.companion;companion.load();}
}
let catalogPage=0, catalogTerm='', catalogVersion=0, recoveryVersion=0;
function rowWithActions(title, note, actions) {
  const row=document.createElement('div');
  row.className='row';
  const main=document.createElement('div');
  main.className='row-main';
  for (const [cls,value] of [['row-title',title],['row-sub',note]]) {
    const line=document.createElement('div');
    line.className=cls;
    line.textContent=value;
    main.append(line);
  }
  row.append(main);
  for (const [label,run] of actions) {
    const button=document.createElement('button');
    button.type='button';
    button.className='btn btn--row-action';
    button.textContent=label;
    button.onclick=run;
    row.append(button);
  }
  return row;
}
async function loadUnfinished() {
  const profile=currentPayload?.profile, version=++recoveryVersion;
  const list=$('#unfinished');
  if (!currentPayload?.configured) { list.hidden=true; return; }
  try {
    const items=await lifeSetting('unfinished');
    if(profile!==currentPayload.profile || version!==recoveryVersion) return;
    list.hidden=!items.length;
    list.replaceChildren(...items.map(item=>{
      const step=item.step;
      const detail=(step ? '上一步 '+step.tool+' · '+(step.ok===true?'已返回成功':step.ok===false?'已返回失败':'结果待核实') : '等待回复时连接中断')+
        (item.attachments?' · 附件请重新选择':'')+'。继续时仅生成文字，不会重复执行操作。';
      const review=()=> {
        openSheet({title:'查看未完成的对话',desc:detail,bodyHtml:'<div id="documentPreview" class="history-text"></div>',confirmText:'继续对话',onConfirm:async()=>{
          if (pendingChats || profile!==currentPayload.profile) throw Error('busy');
          pendingChats++;
          try {
            const reply=await invoke('chat',{text:'请接着处理这条中断的消息。只根据已有信息回答，说明哪些操作仍需核实，不要假设已完成。',resumeId:item.id});
            if(profile===currentPayload.profile) await invoke('pet_command',{kind:'say',value:reply}).catch(()=>{});
          } finally {pendingChats--;loadChatHistory();}
        }});
        $('#documentPreview').textContent=item.text;
      };
      const discard=()=>openSheet({title:'放弃续接这条消息？',desc:'原话仍保存在聊天记录中。',confirmText:'放弃续接',onConfirm:async()=>{
        if(profile!==currentPayload.profile) throw Error('profile_changed');
        await lifeSetting('unfinished',item.id);
        await loadUnfinished();
      }});
      return rowWithActions(item.text,'未完成 · '+new Date(item.at).toLocaleString(),[['查看并继续',review],['放弃',discard]]);
    }));
  } catch { if(version===recoveryVersion) list.hidden=true; }
}
const catalogRequest = opts => lifeSetting('workspace', JSON.stringify(opts));
async function loadCatalog(page=catalogPage) {
  const profile=currentPayload?.profile, version=++catalogVersion;
  const list=$('#catalogRows'), count=$('#catalogCount');
  list.replaceChildren();
  $('#catalogPrev').disabled=$('#catalogNext').disabled=true;
  if(!currentPayload?.configured) return;
  count.textContent='正在查找…';
  try {
    const data=await catalogRequest({query:catalogTerm,offset:page*20});
    if(profile!==currentPayload.profile || version!==catalogVersion) return;
    catalogPage=page;
    $('#catalogPrev').disabled=!page;
    $('#catalogNext').disabled=(page+1)*20>=data.total;
    count.textContent=data.total ? '共 '+data.total+' 项 · 第 '+(page+1)+' 页' : '当前档案中没有匹配的资料';
    list.replaceChildren(...data.items.map(row=>{
      const show=async (offset=0)=>{
        const result=await catalogRequest({item:row.id,offset});
        if(profile!==currentPayload.profile || version!==catalogVersion) return;
        const doc=result.items[0];
        if(!doc || data.revision!==result.revision){await loadCatalog(0);return;}
        const target=({history:'chat',routine:'plans',memory:'data'})[doc.id];
        openSheet({title:doc.title,desc:doc.kind+' · '+doc.source+(doc.updated?' · '+doc.updated:''),
          bodyHtml:'<div id="documentPreview" class="history-text"></div><div id="docPages" class="history-tools"></div>',
          confirmText:target?'前往查看':'完成',onConfirm:()=>{if(target){switchPane(target);if(target==='chat' && $('#historyPanel').hidden) $('#historyToggle').click();}}});
        $('#documentPreview').textContent=doc.text || '通过 '+doc.tool+' 查询';
        for (const [label,at] of [['上一段',offset-4000],['下一段',offset+4000]]) {
          if(at<0 || (at>offset && !doc.more)) continue;
          const button=document.createElement('button');
          button.textContent=label;button.className='btn btn--secondary';
          button.onclick=()=>show(at).catch(()=>closeSheet());
          $('#docPages').append(button);
        }
      };
      return rowWithActions(row.title,row.kind+' · '+row.source+(row.updated?' · '+row.updated:''),[['查看',()=>show().catch(()=>{count.textContent='暂时无法读取，请重新查找。';})]]);
    }));
  } catch {if(version===catalogVersion)count.textContent='目录读取失败，请重新查找。';}
}
$('#catalogForm').onsubmit=e=>{e.preventDefault();catalogTerm=$('#catalogQuery').value.trim();loadCatalog(0);};
$('#catalogReset').onclick=()=>{catalogTerm=$('#catalogQuery').value='';loadCatalog(0);};
$('#catalogPrev').onclick=()=>loadCatalog(catalogPage-1);
$('#catalogNext').onclick=()=>loadCatalog(catalogPage+1);
let dailyEpoch=0;
for (const key of ['readingSpeed','typingSpeed','avoidMode']) {
  $('#'+key).onchange=async event=>{
    const value=event.target.value;
    try{renderState(await invoke('update_settings',{patch:{[key]:key==='avoidMode'?value:Number(value)}}));}
    catch{renderState(currentPayload);}
  };
}
$('#yieldNow').onclick=()=>invoke('pet_command',{kind:'yield',value:true}).catch(()=>{});
const kinds={nickname:'称呼',habit:'习惯',joke:'玩笑',shared:'共同经历',topic:'共同话题',opinion:'个人观点'};
async function loadDaily(action={op:'get'}){
  const profile=currentPayload?.profile, epoch=++dailyEpoch;
  if(!currentPayload?.configured)return;
  const status=$('#dailyStatus');
  try{
    const {preferences:p,advice,scheduled,manualUntil}=await lifeSetting('daily',JSON.stringify(action));
    if(profile!==currentPayload.profile || epoch!==dailyEpoch)return;
    const explain=v=>v.wake?v.wake+' 起床 · '+v.rest+' 休息（'+v.days+' 天）':'有效记录 '+v.days+' 天，暂不建议';
    $('#scheduleAdvice').textContent=(p.declined?'已拒绝上次建议\n':'')+'工作日  '+explain(advice.weekday)+'\n周末  '+explain(advice.weekend)+'\n'+(scheduled?'正在按建议休息':p.auto?manualUntil>Date.now()/1000?'手动操作优先':'自动作息已开启':'仅提供建议');
    $('#autoRhythm').checked=p.auto;
    $('#minuteAdjust').value=p.adjust;
    $('#capturePosts').checked=p.capture;
    for(const k of ['hosts','interests','muted'])$('#post'+k[0].toUpperCase()+k.slice(1)).value=p[k].join('、');
    $('#postList').replaceChildren(...p.posts.map(post=>rowWithActions(post.title,post.host+' · '+new Date(post.time).toLocaleDateString(),[
      ['查看',()=>{openSheet({title:post.title,desc:post.excerpt,bodyHtml:'<div id="postLink" class="history-text"></div>',confirmText:'完成'});$('#postLink').textContent=post.url;}],
      ['不感兴趣',()=>openSheet({title:'减少此类分享？',desc:'这篇文章命中的兴趣词会加入不感兴趣列表，可在阅读偏好中移除。',confirmText:'确认',onConfirm:()=>loadDaily({op:'dislike',id:post.id})})],
      ['移除',()=>loadDaily({op:'remove',id:post.id})],
    ])));
    if(!p.posts.length)$('#postList').textContent='暂无匹配文章';
    $('#relationList').replaceChildren(...p.relations.map(row=>{
      const controls=[];
      if(!row.active)controls.push(['启用',()=>loadDaily({op:'accept',id:row.id})]);
      controls.push(['遗忘',()=>loadDaily({op:'stop',id:row.id})]);
      controls.push(['纠正',()=>{
        const opinion=row.kind==='opinion';
        openSheet({title:'纠正'+kinds[row.kind],desc:'保存后按你的修改使用，原有的证据不再计入。',confirmText:'保存',
          bodyHtml:'<label>内容<input class="text-field" id="correctLabel" maxlength="80"></label>'+
            (opinion?'<label>大肥鱼的观点<input class="text-field" id="correctView" maxlength="160"></label>':'')+
            '<label>适用场景<input class="text-field" id="correctScene" maxlength="100"></label>',
          onConfirm:()=>{
            if(profile!==currentPayload?.profile)return;
            return loadDaily({op:'correct',id:row.id,kind:row.kind,label:$('#correctLabel').value,
              scene:$('#correctScene').value,perspective:opinion?$('#correctView').value:''});
          }});
        $('#correctLabel').value=row.label;
        $('#correctScene').value=row.scene;
        if(opinion)$('#correctView').value=row.perspective;
      }]);
      const days=row.proof.length;
      const basis=days?days+' 天原话'+(days>=3?' · 多次出现':''):'手动设置';
      return rowWithActions(kinds[row.kind]+' · '+row.label,[row.active?'使用中':'待确认',row.scene,
        row.perspective&&'大肥鱼的观点　'+row.perspective,basis,
        ...row.proof.map(x=>x.day+'　'+x.quote)].filter(Boolean).join('\n'),controls);
    }));
    if(!p.relations.length)$('#relationList').textContent='暂无已启用的内容或待确认的建议';
    if(action.op==='add')$('#relationPerspective').value=$('#relationText').value=$('#relationScene').value='';
    status.textContent=action.op==='get'?'':'已保存';
  }catch(e){
    if(epoch===dailyEpoch)status.textContent=String(e).includes('check_sources')?'请开启浏览器权限，并填写完整域名和兴趣词。':'未完成，请检查输入或重新连接。';
  }
}
$('#dailyRefresh').onclick=()=>loadDaily();
$('#applyRhythm').onclick=()=>loadDaily({op:'schedule',auto:$('#autoRhythm').checked,adjust:Math.round(Number($('#minuteAdjust').value))});
$('#declineRhythm').onclick=()=>loadDaily({op:'decline'});
$('#saveSources').onclick=()=>loadDaily({op:'sources',capture:$('#capturePosts').checked,hosts:$('#postHosts').value,interests:$('#postInterests').value,muted:$('#postMuted').value});
$('#relationKind').onchange=()=>{$('#relationOpinion').hidden=$('#relationKind').value!=='opinion';};
$('#addRelation').onclick=()=>loadDaily({op:'add',perspective:$('#relationKind').value==='opinion'?$('#relationPerspective').value:'',kind:$('#relationKind').value,label:$('#relationText').value,scene:$('#relationScene').value});
const initial = await invoke('get_settings');
domI18n = startDomI18n(initial.settings?.uiLanguage || 'auto');
uiLang = domI18n.locale;
growthLabels = learningLabels(uiLang);
updateCompanionLanguage();
renderState(initial);
switchPane(initial.settings?.lastPane || 'pet', false);
invoke('is_settings_maximized').then(syncWindowMaximized).catch(() => {});

try {
  await listen('settings-window-state', e => {
    syncWindowMaximized(Boolean(e.payload?.maximized));
  });
  await listen('review-unfinished', () => switchPane('chat'));
  await listen('recovery-status', () => { if (!$('#pane-chat').hidden) loadChatHistory(); });
  await listen('settings-changed', e => {
    const changed=currentPayload?.profile!==e.payload.profile;
    renderState(e.payload);
    if(changed && !$('#pane-companion').hidden)companion.load();
    if(changed && !$('#pane-plans').hidden)loadDaily();
    if (!$('#pane-data').hidden) loadCatalog();
    if (!$('#pane-plans').hidden) {
      loadOverview();
      loadFrontierJournal();
      loadRoutine();
    }
    if (!$('#pane-chat').hidden) loadChatHistory();
  });
  await listen('chat-running', ({ payload }) => {
    if (payload.epoch < chatEpoch) return;
    chatEpoch = payload.epoch;
    $('#chatPauseBtn').hidden = !payload.busy;
  });
  await listen('chat-updated', () => {
    if (!$('#pane-chat').hidden && !pendingChats) loadChatHistory();
  });
  await listen('pet-state', e => {
    if (typeof e.payload?.sleeping === 'boolean') {
      $('#sleepSwitch').setAttribute('aria-checked', String(e.payload.sleeping));
    }
  });
} catch {}
