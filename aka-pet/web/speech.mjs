import { presentation } from './motion.mjs';

export const DEFAULT_MAX_CHARS = 48;

// Only explicit short lines form a burst. Wrapped pages and formatted blocks keep their layout.
export function chatLines(text, literal = false) {
  if (literal || !text.includes('\n')) return [text];
  const lines = text.split(/\r?\n/);
  if (lines.length > 3 || lines.some(line =>
    !line.trim() || line.length > 48 || [...line].length > 24 ||
    /^(?:\s|[-*+>]\s|#{1,6}\s|\d+[.)、]|\|)|[\t`]/.test(line))) return [text];
  return lines;
}

export function lineIntervalMs(text, readingSpeed = 100) {
  const interval = 420 + [...text].length * 32;
  return Math.round(Math.min(900, Math.max(450, interval * readingSpeed / 100)));
}

const SENTENCE_END = /[。！？!?…；;]/;
const CLAUSE_END = /[，、,：:]/;
const TRAILING_CLOSER = /^[”’"'」』》）】\])]+/;
const URL_PATTERN = /https?:\/\/[^\s]+/g;

function maskUrls(text) {
  const urls = [];
  const masked = text.replace(URL_PATTERN, match => {
    const idx = urls.length;
    urls.push(match);
    return `\uE000${idx}\uE001`;
  });
  return { masked, urls };
}

function unmaskUrls(text, urls) {
  if (!urls.length) return text;
  return text.replace(/\uE000(\d+)\uE001/g, (_, i) => urls[Number(i)] ?? '');
}

function splitByPattern(text, pattern) {
  const parts = [];
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (!pattern.test(ch)) continue;
    // Do not split decimal numbers or version numbers like 2.4.8 or 3.14
    if (ch === '.' && i > 0 && i + 1 < text.length && /\d/.test(text[i - 1]) && /\d/.test(text[i + 1])) {
      continue;
    }
    let end = i + 1;
    // Consume consecutive sentence-ending marks like "！！" or "……"
    while (end < text.length && pattern.test(text[end])) end++;
    // Keep closing quotes/brackets attached to the sentence
    const rest = text.slice(end);
    const closer = TRAILING_CLOSER.exec(rest);
    if (closer) end += closer[0].length;
    const piece = text.slice(start, end).trim();
    if (piece) parts.push(piece);
    start = end;
    i = end - 1;
  }
  const tail = text.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function splitLongPiece(piece, maxChars) {
  if (piece.length <= maxChars) return [piece];

  // Try splitting on clause punctuation (comma, ideographic comma, colon)
  const clauses = splitByPattern(piece, CLAUSE_END);
  if (clauses.length > 1) {
    const packed = packPieces(clauses, maxChars);
    if (packed.every(p => p.length <= Math.round(maxChars * 1.35))) {
      return packed;
    }
    return packed.flatMap(p => hardSplit(p, maxChars));
  }
  return hardSplit(piece, maxChars);
}

function hardSplit(piece, maxChars) {
  if (piece.length <= Math.round(maxChars * 1.25)) return [piece];
  // If piece contains spaces (e.g. English prose), split on word boundaries
  if (/\s/.test(piece)) {
    const words = piece.split(/(\s+)/);
    const out = [];
    let cur = '';
    for (const w of words) {
      if (cur && cur.length + w.length > maxChars) {
        if (cur.trim()) out.push(cur.trim());
        cur = w.trimStart();
      } else {
        cur += w;
      }
    }
    if (cur.trim()) out.push(cur.trim());
    if (out.length > 1) return out;
  }
  // Fallback for unbroken CJK/symbol string without punctuation
  const out = [];
  for (let i = 0; i < piece.length; i += maxChars) {
    out.push(piece.slice(i, i + maxChars));
  }
  return out;
}

function packPieces(pieces, maxChars) {
  const out = [];
  let cur = '';
  for (const piece of pieces) {
    if (!piece) continue;
    if (!cur) {
      cur = piece;
      continue;
    }
    const needsSpace = /[A-Za-z0-9]$/.test(cur) && /^[A-Za-z0-9]/.test(piece);
    const joined = needsSpace ? `${cur} ${piece}` : `${cur}${piece}`;
    if (joined.length <= maxChars) {
      cur = joined;
    } else {
      out.push(cur);
      cur = piece;
    }
  }
  if (cur) out.push(cur);

  // Merge a tiny orphan tail into the previous beat if it won't overflow much
  if (out.length >= 2 && out[out.length - 1].length <= 8) {
    const prev = out[out.length - 2];
    const last = out[out.length - 1];
    const needsSpace = /[A-Za-z0-9]$/.test(prev) && /^[A-Za-z0-9]/.test(last);
    const merged = needsSpace ? `${prev} ${last}` : `${prev}${last}`;
    if (merged.length <= maxChars + 12) {
      out.splice(out.length - 2, 2, merged);
    }
  }
  return out;
}

function splitParagraph(text, maxChars) {
  const trimmed = text.trim();
  if (!trimmed) return [];
  if (trimmed.length <= maxChars) return [trimmed];

  const { masked, urls } = maskUrls(trimmed);
  const sentences = splitByPattern(masked, SENTENCE_END);
  const refined = sentences.flatMap(s => splitLongPiece(s, maxChars));
  const packed = packPieces(refined, maxChars);
  return packed.map(p => unmaskUrls(p, urls)).filter(Boolean);
}

export function sanitizeSpeech(rawText) {
  if (typeof rawText !== 'string') return '';
  return rawText
    .replace(/<think>[\s\S]*?(?:<\/think>|$)/gi, '')
    .replace(/\*\*([^*\n]+)\*\*/g, '$1')
    .replace(/\[cue\??(?::[^\]]*)?\]/gi, '')
    .trim();
}

/**
 * Splits a model reply into sequential speech beats.
 * Each beat carries `{ text, mood, move? }`, preserving per-paragraph `[mood]`
 * and `[move:...]` cues while auto-splitting long paragraphs into bite-sized bubbles.
 */
export function speechBeats(rawText, { maxChars = DEFAULT_MAX_CHARS, initialMood = 'calm', literal = false, trackCues = false } = {}) {
  if (typeof rawText !== 'string') return [];
  if (literal) return rawText ? [{text:rawText, mood:initialMood, literal:true}] : [];
  const normalized = sanitizeSpeech(rawText).replace(/\r\n?/g, '\n').trim();
  if (!normalized) return [];

  const paragraphs = normalized.split(/\n+/).map(p => p.trim()).filter(Boolean);
  const beats = [];
  let lastMood = initialMood;

  for (const para of paragraphs) {
    const parsed = presentation(para, null);
    const mood = parsed.mood ?? lastMood;
    lastMood = mood;
    const chunks = splitParagraph(parsed.text, maxChars);
    if (!chunks.length) chunks.push("");
    chunks.forEach((chunk, index) => {
      const beat = { mood, text: chunk };
      // Only an actual cue renews the expression, never an inherited bubble.
      if (trackCues && index === 0 && parsed.mood) beat.explicitMood = true;
      if (index === 0 && parsed.act) beat.act = parsed.act;
      if (index === 0 && parsed.move) beat.move = parsed.move;
      beats.push(beat);
    });
  }

  return beats;
}

export function speechSequence(rawText, options = {}) {
  // Unsolicited speech can arrive without a preceding replyParts call.
  if (!options.literal && typeof rawText === 'string' && rawText.includes('\n')) {
    const parts = replyParts(rawText);
    if (parts.literal) return speechBeats(parts.text, { ...options, literal: true });
  }
  const beats = speechBeats(rawText, options);
  if (options.literal || beats.length < 2 || beats.length > 3) return beats;
  const lines = chatLines(speechText(rawText));
  if (lines.length === beats.length && beats.every((b, i) => b.text === lines[i])) {
    for (const beat of beats.slice(0, -1)) {
      beat.intervalMs = lineIntervalMs(beat.text, options.readingSpeed);
    }
  }
  return beats;
}

/**
 * Reading hold duration (ms) after a beat finishes typing.
 * Intermediate beats stay shorter so the conversation flows naturally;
 * the final beat lingers longer before auto-hiding.
 */
export function beatHoldMs(text, isLast) {
  const len = String(text ?? '').length;
  if (isLast) return Math.max(4500, Math.min(12000, 2600 + len * 95));
  return Math.max(1500, Math.min(4800, 1000 + len * 55));
}

export function speechText(raw){
  return sanitizeSpeech(raw).split(/\r?\n/).map(p=>presentation(p.trim()).text).join('\n').trim();
}

// The host supplies the original request for both live replies and history.
// Tokens quoted by the user and code are data, never animation instructions.
export function replyParts(raw, request = '') {
  const source = typeof raw === 'string' ? raw.replace(/<think>[\s\S]*?(?:<\/think>|$)/gi, '').trim() : '';
  // Some providers serialize a final answer call as text. Never dispatch that text as an action.
  if (!request.includes('[checked_reply') && /^\[checked_reply\s/.test(source)) {
    const field = source.match(/^\[checked_reply\s+(?:(?:format="\w+"|maxChars=\d+)\s+)*text=("(?:[^"\\]|\\.)*")(?:\s+(?:format="\w+"|maxChars=\d+))*\]$/);
    if (field) {
      try { return {text:JSON.parse(field[1]), literal:true}; } catch {}
    }
  }
  const tokens = source.match(/\[[^\]\n]{1,64}\]|【[^】\n]{1,64}】/g) || [];
  const quoted = tokens.some(token => request.includes(token)) ||
    (source.includes('\n') && request.replace(/\r\n/g, '\n').includes(source.replace(/\r\n/g, '\n')));
  const code = source.includes("```") || /^~~~/m.test(source) ||
    (source.includes('\n') && /^(?: {4}|\t|(?:const|let|var|def|fn|function|import|return)\s|[\w.]+\(.*\);?$)/m.test(source));
  let structured = false;
  if (/^[\[{]/.test(source)) {
    try { JSON.parse(source); structured = true; } catch {}
  }
  if (quoted || code || structured) {
    const text = source.replace(/^\[(?:calm|joy|curious|blush|sad|wave|平静|开心|好奇|害羞|难过|挥手)\]\s*/i,
      cue => request.includes(cue.trim()) ? cue : '');
    return {text, literal:true};
  }
  return {text:speechText(source), literal:false};
}
