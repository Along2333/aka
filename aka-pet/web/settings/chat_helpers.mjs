//! Chat message sanitization, perception note formatting, and history helpers.

import { renderStickerFragment } from '../stickers.mjs';
import { chatLines, lineIntervalMs } from '../speech.mjs';

export function stripPerceptionBlocks(raw) {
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

export function cleanUserText(raw) {
  return stripPerceptionBlocks(raw).trim();
}

export function isPerceptionText(raw) {
  const s = String(raw || '').trim();
  if (!s) return false;
  return /^The user picked up and released Aka on the desktop\./i.test(s)
    || stripPerceptionBlocks(s).trim() === '';
}

export function formatPerceptionNote(raw) {
  const s = String(raw || '').trim();
  let body = stripPerceptionBlocks(s)
    .replace(/React briefly and naturally in the user's language\.?/gi, '')
    .replace(/^The user picked up and released Aka on the desktop\.\s*Force level:\s*[^.]*\.\s*/i, '')
    .replace(/^The user picked up and released Aka on the desktop\.?\s*/i, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (!body) {
    body = /^The user picked up and released Aka/i.test(s) ? '拎起并放下了桌宠' : '触发桌面感知';
  }
  if (/^(?:触发感知|桌面感知)/.test(body)) return body;
  return `触发感知 · ${body}`;
}

export function appendChatNote(log, text, { kind = 'perception', detail = '' } = {}) {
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

function message(text, literal, pending = false) {
  const msg = document.createElement('div');
  msg.className = 'chat-msg';
  if (!pending) msg.dataset.i18nSkip = '';
  msg.replaceChildren(literal ? text : renderStickerFragment(text));
  return msg;
}

export function appendChatBubble(log, role, text, pending = false, literal = false, tr = s => s) {
  if (!log) return null;
  const empty = log.querySelector('.chat-empty');
  if (empty) empty.remove();
  const row = document.createElement('div');
  row.className = `chat-row ${role === 'user' ? 'is-user' : 'is-bot'}`;
  const who = document.createElement('div');
  who.className = 'chat-who';
  who.textContent = tr(role === 'user' ? '你' : '桌宠');
  const msg = message(text, literal, pending);
  if (pending) msg.style.opacity = '0.72';
  row.append(who, msg);
  log.append(row);
  log.scrollTop = log.scrollHeight;
  return row;
}

// Each turn owns one sender label. A new turn can finish the previous row synchronously.
export function createChatReplies(log, tr) {
  let current;
  function stop(finish = false) {
    if (!current) return;
    const { row, remaining, timer } = current;
    clearTimeout(timer);
    current = null;
    if (finish && row.parentNode === log) {
      for (const text of remaining) row.append(message(text, false));
    }
  }
  function show({ text, literal }, { live = false, readingSpeed = 100 } = {}) {
    stop(true);
    const [first, ...remaining] = chatLines(text, literal);
    const row = appendChatBubble(log, 'bot', first, false, literal, tr);
    if (!remaining.length) return row;
    const turn = current = { row, remaining };
    if (!live) {
      stop(true);
      log.scrollTop = log.scrollHeight;
      return row;
    }
    const advance = () => {
      if (turn !== current) return;
      if (row.parentNode !== log) return stop();
      const follow = log.scrollHeight - log.scrollTop - log.clientHeight < 32;
      const next = remaining.shift();
      const msg = message(next, false);
      msg.classList.add('is-arriving');
      row.append(msg);
      if (follow) log.scrollTop = log.scrollHeight;
      if (remaining.length) turn.timer = setTimeout(advance, lineIntervalMs(next, readingSpeed));
      else current = null;
    };
    turn.timer = setTimeout(advance, lineIntervalMs(first, readingSpeed));
    return row;
  }
  return { show, stop, get active() { return Boolean(current); } };
}
