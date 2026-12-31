import { submitOnReturn } from '../composer.mjs';
import { loadUserStickers, getStickers, stickerButton } from '../stickers.mjs';
import { replyParts } from '../speech.mjs';
import {
  cleanUserText, isPerceptionText, formatPerceptionNote, createChatReplies,
  appendChatNote as appendChatNoteTo, appendChatBubble as appendChatBubbleTo,
} from './chat_helpers.mjs';

export function createChatPanel({ $, invoke, getPayload, loadUnfinished, tr, notices }) {
  const appendChatNote = (text, opts) => appendChatNoteTo($('#chatLog'), text, opts);
  const appendChatBubble = (role, text, pending = false, literal = false) =>
    appendChatBubbleTo($('#chatLog'), role, text, pending, literal, tr);

  const log = $('#chatLog');
  const replies = createChatReplies(log, tr);
  let pendingChats = 0, chatEpoch = 0, generation = 0, historyRequest = 0;
  let desktopTurn = false;

  function reset() {
    generation++;
    historyRequest++;
    pendingChats = 0;
    desktopTurn = false;
    replies.stop();
    log.replaceChildren();
  }

  function finish() {
    desktopTurn = false;
    replies.stop(true);
  }

  function visible() {
    return !$('#pane-chat').hidden && !log.hidden && !document.hidden;
  }

  function show(parts, live) {
    replies.show(parts, { live: live && visible(), readingSpeed: getPayload().settings?.readingSpeed });
  }

  async function load(live = false) {
    loadUnfinished();
    const configured = Boolean(getPayload()?.configured);
    $('#chatOffline').hidden = configured;
    $('#chatShell').hidden = !configured;
    if (!configured) return reset();
    if (pendingChats || (!live && replies.active)) return;
    const id = ++historyRequest;
    try {
      const res = await invoke('get_chat_history');
      if (id !== historyRequest) return;
      replies.stop();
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
        const {text:r, literal} = replyParts(turn.reply, cleanUserText(rawText));
        if (src === 'desktop' || isPerceptionText(rawText)) {
          appendChatNote(formatPerceptionNote(rawText), { kind: 'perception', detail: rawText });
        } else if (src === 'reflection') {
          if (r) appendChatNote(tr('自主思考'), { kind: 'reflection' });
        } else {
          const u = cleanUserText(rawText);
          if (u) appendChatBubble('user', u);
        }
        if (r) show({ text: r, literal }, live && turn === turns.at(-1) && !paused.length);
      }
      for (const item of paused) appendChatBubble('user', item.text);
      if (paused.length) appendChatNote(tr('已暂停，可继续补充或换个话题。'), { kind: 'reflection' });
      log.scrollTop = log.scrollHeight;
    } catch {
      if (id !== historyRequest) return;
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

  $('#chatPauseBtn').onclick = () => invoke('pause_chat').catch(() => appendChatBubble('bot', tr('暂停失败，请重试。')));

  $('#chatForm').onsubmit = async e => {
    e.preventDefault();
    const input = $('#chatInput');
    const text = input.value.trim();
    if (!text) return;
    finish();
    historyRequest++;
    const session = generation;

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
        try {
          await invoke('pet_command', { kind: 'act', value: act });
          if (session === generation) appendChatBubble('bot', notices().actionSent + ' · ' + act);
        } catch { if (session === generation) appendChatBubble('bot', notices().actionFailed); }
      }
      return;
    }

    if (!getPayload()?.configured) return;
    input.value = '';
    resizeChatInput();
    pendingChats++;
    input.focus();
    appendChatBubble('user', text);
    const waitingRow = appendChatBubble('bot', tr('正在思考…'), true);

    try {
      const reply = await invoke('chat', { text });
      if (session !== generation) return;
      waitingRow.remove();
      const parts = replyParts(reply, text);
      show({ text: parts.text || '…', literal: parts.literal }, true);
      await invoke('pet_command', { kind: 'say', value: parts.literal ? parts : reply }).catch(() => {});
    } catch (err) {
      if (session !== generation) return;
      waitingRow.remove();
      if (String(err) === 'interrupted') return;
      if (String(err) === 'paused') { appendChatNote(tr('已暂停'), { kind: 'reflection' }); return; }
      if (String(err) === 'user_takeover') { appendChatBubble('bot', tr('已暂停电脑操作。')); return; }
      appendChatBubble('bot', tr(`发送失败：${err}`));
      if (!input.value) {
        input.value = text;
        resizeChatInput();
      }
    } finally {
      if (session === generation) pendingChats--;
    }
  };

  async function resume(resumeId) {
    const session = generation;
    pendingChats++;
    historyRequest++;
    finish();
    try {
      const reply = await invoke('chat', { text: '请接着处理这条中断的消息。只根据已有信息回答，说明哪些操作仍需核实，不要假设已完成。', resumeId });
      if (session !== generation) return;
      const parts = replyParts(reply);
      await invoke('pet_command', { kind: 'say', value: parts.literal ? parts : reply }).catch(() => {});
    } finally {
      if (session === generation) {
        pendingChats--;
        load(true);
      }
    }
  }

  function running({ epoch, busy }) {
    if (epoch < chatEpoch) return;
    chatEpoch = epoch;
    $('#chatPauseBtn').hidden = !busy;
    if (busy) {
      finish();
      desktopTurn = !pendingChats && visible();
    }
  }

  function updated(payload) {
    if (payload?.cleared) reset();
    const live = desktopTurn && payload?.updated === true;
    if (live) desktopTurn = false;
    if (!$('#pane-chat').hidden && !pendingChats) return load(live);
  }

  return { load, reset, finish, resume, running, updated, get busy() { return pendingChats > 0; } };
}
