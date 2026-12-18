import { learningLabels } from './learning-strings.mjs';
import { listSeedPersonas } from './personas.mjs';
import { SUPPORTED_LANGS, resolveLocale } from './strings.mjs';
import { LANGUAGE_NATIVE_NAMES, startDomI18n, translateText } from './i18n.mjs';
import { BUILTIN_STICKERS, getStickers, setStickers, renderStickerFragment } from './stickers.mjs';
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
  plans: '打算与自主',
  tools: '工具库',
  data: '人格与数据',
};

const actionGroups = [
  {
    title: '日常活动与互动',
    items: [
      ['招手', 'wave'], ['静坐品茶', 'sip-tea'], ['摇扇', 'fan'], ['执扇掩笑', 'shy-fan'],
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

/* ---------- 渲染 77 种动作与表情 ---------- */
function renderActions(filter = '') {
  const q = filter.trim().toLowerCase();
  const root = $('#actionsContainer');
  root.innerHTML = '';
  for (const group of actionGroups) {
    const matched = group.items.filter(([zh, id]) =>
      !q || zh.includes(q) || translateText(uiLang, zh).toLowerCase().includes(q) || id.includes(q)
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
  if (target === 'chat') loadChatHistory();
  if (target === 'memory') loadMemories($('#memorySearch').value);
  if (target === 'plans' || target === 'data') loadOverview();
  if (target === 'plans') loadFrontierJournal();
}

$$('.sidebar-item').forEach(btn => {
  btn.onclick = () => switchPane(btn.dataset.pane, true);
});

/* ---------- 渲染公共状态 ---------- */
function renderState(payload) {
  currentPayload = payload;
  const s = payload.settings;
  const rawLanguage = typeof s.uiLanguage === 'string' ? s.uiLanguage : 'auto';
  if (domI18n && rawLanguage !== domI18n.raw) {
    domI18n.setLanguage(rawLanguage);
    uiLang = domI18n.locale;
    growthLabels = learningLabels(uiLang);
    renderActions($('#actionSearch').value);
    if (!$('#pane-plans').hidden) loadOverview();
  }
  buildLanguageOptions(rawLanguage);
  $('#sleepSwitch').setAttribute('aria-checked', String(Boolean(payload.sleeping)));

  const figMode = s.figureMode || 'fox';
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
  if ($('#phoneSwitch')) $('#phoneSwitch').setAttribute('aria-checked', String(Boolean(s.allowPhone)));
  if ($('#phoneUrlInput')) $('#phoneUrlInput').value = s.phoneMcpUrl || '';
  if ($('#phoneTokenInput')) {
    $('#phoneTokenInput').placeholder = payload.hasPhoneToken
      ? '已保存 Token，留空则沿用'
      : '留空表示无 Token 鉴权';
  }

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
  renderCustomFigures(activeMode ?? currentPayload?.settings?.figureMode ?? 'fox');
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
  ['#phoneSwitch', 'allowPhone'],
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
if ($('#testPhoneBtn')) {
  $('#testPhoneBtn').onclick = async () => {
    const fb = $('#phoneFeedback');
    $('#testPhoneBtn').disabled = true;
    fb.textContent = '正在连接手机 MCP…';
    try {
      const res = await invoke('test_phone_mcp', {
        url: $('#phoneUrlInput')?.value.trim() || '',
        token: $('#phoneTokenInput')?.value || '',
      });
      const preview = Array.isArray(res.tools) && res.tools.length
        ? `（${res.tools.slice(0, 4).join(', ')}${res.tools.length > 4 ? '…' : ''}）`
        : '';
      fb.textContent = `连接成功 · 发现 ${res.count ?? 0} 个手机工具${preview} · ${res.elapsedMs ?? 0}ms`;
    } catch (err) {
      fb.textContent = `连接失败：${err}`;
    } finally {
      $('#testPhoneBtn').disabled = false;
    }
  };
}
if ($('#savePhoneBtn')) {
  $('#savePhoneBtn').onclick = async () => {
    const fb = $('#phoneFeedback');
    $('#savePhoneBtn').disabled = true;
    fb.textContent = '正在保存手机配置…';
    try {
      const payload = await invoke('save_phone_config', {
        enabled: $('#phoneSwitch')?.getAttribute('aria-checked') === 'true',
        url: $('#phoneUrlInput')?.value.trim() || '',
        token: $('#phoneTokenInput')?.value || '',
      });
      if ($('#phoneTokenInput')) $('#phoneTokenInput').value = '';
      renderState(payload);
      fb.textContent = '手机联动配置已保存并立即生效';
    } catch (err) {
      fb.textContent = `保存失败：${err}`;
    } finally {
      $('#savePhoneBtn').disabled = false;
    }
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
      desc: `切换后，资料「${profile}」的人格、记忆摘要与近期对话会发送给新服务地址（${url}）。如需隔离，请先修改资料身份名称。`,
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
    const res = await invoke('recall_memories', { query });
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
      row.querySelector('.row-title').textContent = summary;
      const meta = [`ID: ${item.id ?? '—'}`];
      if (item.occurredAt || item.date) meta.push(item.occurredAt || item.date);
      if (item.verification) meta.push(item.verification);
      if (item.kind) meta.push(item.kind);
      row.querySelector('.row-sub').textContent = meta.join(' · ');
      const [correctBtn, forgetBtn] = row.querySelectorAll('button');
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
  } catch {}
};

$('#autoSecondsSelect').onchange = async e => {
  if ($('#autoSwitch').getAttribute('aria-checked') === 'true') {
    await invoke('set_autonomy', { seconds: Number(e.target.value) }).catch(() => {});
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

$('#clearHistoryBtn').onclick = () => openSheet({
  title: '清空当前对话历史？',
  desc: '此操作会清除 desktop 会话中的近期聊天记录，且无法撤销。长期记忆与打算不受影响。',
  confirmText: '清空历史',
  destructive: true,
  onConfirm: async () => {
    await invoke('clear_history').catch(() => {});
  },
});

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
  msg.replaceChildren(renderStickerFragment(text));
  if (pending) msg.style.opacity = '0.72';
  row.append(who, msg);
  log.append(row);
  log.scrollTop = log.scrollHeight;
  return row;
}

async function loadChatHistory() {
  const configured = Boolean(currentPayload?.configured);
  $('#chatOffline').hidden = configured;
  $('#chatShell').hidden = !configured;
  if (!configured) return;
  const log = $('#chatLog');
  try {
    const res = await invoke('get_chat_history');
    const turns = Array.isArray(res?.turns) ? res.turns : [];
    log.innerHTML = '';
    if (!turns.length) {
      log.innerHTML = `<div class="chat-empty">${tr('还没有历史对话，在下方输入一句和桌宠打个招呼吧。')}</div>`;
      return;
    }
    for (const turn of turns) {
      const src = turn.source || 'user';
      const rawText = String(turn.text || '');
      const r = cleanReplyText(turn.reply);
      if (src === 'desktop' || isPerceptionText(rawText)) {
        appendChatNote(formatPerceptionNote(rawText), { kind: 'perception', detail: rawText });
      } else if (src === 'reflection') {
        if (r) appendChatNote(tr('自主思考'), { kind: 'reflection' });
      } else {
        const u = cleanUserText(rawText);
        if (u) appendChatBubble('user', u);
      }
      if (r) appendChatBubble('bot', r);
    }
    log.scrollTop = log.scrollHeight;
  } catch {
    log.innerHTML = `<div class="chat-empty">${tr('无法读取历史对话，请确认模型已连接。')}</div>`;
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
    const custom = await invoke('list_user_stickers');
    const byName = new Map(BUILTIN_STICKERS.map(s => [s.name, s]));
    if (Array.isArray(custom)) {
      for (const s of custom) {
        if (s && typeof s.name === 'string' && typeof s.url === 'string') {
          byName.set(s.name, { name: s.name, group: 'custom', url: s.url });
        }
      }
    }
    setStickers([...byName.values()]);
  } catch {}
}

async function ensureChatStickers() {
  const grid = $('#chatStickerGrid');
  if (!grid) return;
  await syncChatStickers();
  const items = getStickers();
  grid.innerHTML = '';
  for (const s of items) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'chat-sticker-item';
    btn.title = `[${s.name}]`;
    btn.setAttribute('aria-label', s.name);
    const img = document.createElement('img');
    img.src = s.url;
    img.alt = `[${s.name}]`;
    btn.append(img);
    btn.onclick = () => {
      const el = $('#chatInput');
      const token = `[${s.name}]`;
      const start = el.selectionStart ?? el.value.length;
      const end = el.selectionEnd ?? el.value.length;
      el.value = el.value.slice(0, start) + token + el.value.slice(end);
      el.focus();
      const pos = start + token.length;
      el.setSelectionRange(pos, pos);
      resizeChatInput();
      closeChatStickerTray();
    };
    grid.append(btn);
  }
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
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    $('#chatForm').requestSubmit();
  }
});

$('#chatForm').onsubmit = async e => {
  e.preventDefault();
  const input = $('#chatInput');
  const text = input.value.trim();
  if (!text) return;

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
  const btn = $('#chatSendBtn');
  btn.disabled = true;
  input.disabled = true;
  appendChatBubble('user', text);
  const waitingRow = appendChatBubble('bot', tr('正在思考…'), true);
  invoke('pet_command', { kind: 'thinking', value: 'start' }).catch(() => {});
  try {
    const reply = await invoke('chat', { text });
    if (waitingRow) waitingRow.remove();
    const cleaned = cleanReplyText(reply) || '…';
    appendChatBubble('bot', cleaned);
    await invoke('pet_command', { kind: 'say', value: reply }).catch(() => {});
  } catch (err) {
    if (waitingRow) waitingRow.remove();
    appendChatBubble('bot', tr(`发送失败：${err}`));
    if (!input.value) {
      input.value = text;
      resizeChatInput();
    }
  } finally {
    invoke('pet_command', { kind: 'thinking', value: 'end' }).catch(() => {});
    btn.disabled = false;
    input.disabled = false;
    input.focus();
  }
};

/* ---------- Sheet 弹窗 ---------- */
function openSheet({ title, desc, bodyHtml = '', confirmText = '确定', destructive = false, onConfirm }) {
  $('#sheetTitle').textContent = title;
  $('#sheetDesc').textContent = desc;
  $('#sheetBody').innerHTML = bodyHtml;
  const ok = $('#sheetConfirm');
  ok.textContent = confirmText;
  ok.className = destructive ? 'btn btn--destructive' : 'btn btn--prominent';
  ok.onclick = async () => {
    ok.disabled = true;
    try {
      await onConfirm?.();
      closeSheet();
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

    const projects = (data?.projects || []).filter(p => p.status === 'active' || p.status === 'paused');
    renderFrontierList($('#frontierProjectsList'), '跨天个人小项目', projects, p => ({
      id: p.id,
      title: `项目（${p.status}）· ${p.title}`,
      sub: p.nextStep ? `下一步：${p.nextStep}` : (p.motivation || '持续推进中'),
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
const initial = await invoke('get_settings');
domI18n = startDomI18n(initial.settings?.uiLanguage || 'auto');
uiLang = domI18n.locale;
growthLabels = learningLabels(uiLang);
renderState(initial);
switchPane(initial.settings?.lastPane || 'pet', false);
invoke('is_settings_maximized').then(syncWindowMaximized).catch(() => {});

try {
  await listen('settings-window-state', e => {
    syncWindowMaximized(Boolean(e.payload?.maximized));
  });
  await listen('settings-changed', e => {
    renderState(e.payload);
    if (!$('#pane-plans').hidden) {
      loadOverview();
      loadFrontierJournal();
    }
    if (!$('#pane-chat').hidden) loadChatHistory();
  });
  await listen('chat-updated', () => {
    if (!$('#pane-chat').hidden && !$('#chatSendBtn').disabled) loadChatHistory();
  });
  await listen('pet-state', e => {
    if (typeof e.payload?.sleeping === 'boolean') {
      $('#sleepSwitch').setAttribute('aria-checked', String(e.payload.sleeping));
    }
  });
} catch {}
