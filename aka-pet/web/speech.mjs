import { presentation } from './motion.mjs';

export const DEFAULT_MAX_CHARS = 48;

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

const DSML_BLOCK = /<\s*\/?\s*[|\uFF5C\u2502\u2503\u2223\u00A6\u4E28][\s|\uFF5C\u2502\u2503\u2223\u00A6\u4E28]*DSML[\s\S]*$/i;

export function sanitizeSpeech(rawText) {
  if (typeof rawText !== 'string') return '';
  let s = rawText.replace(/<think>[\s\S]*?(?:<\/think>|$)/gi, '');
  // Strip any leaked DeepSeek DSML tool-call markup (closed or truncated)
  s = s.replace(
    /<\s*[|\uFF5C\u2502\u2503\u2223\u00A6\u4E28][\s|\uFF5C\u2502\u2503\u2223\u00A6\u4E28]*DSML[\s\S]*?<\s*\/\s*[|\uFF5C\u2502\u2503\u2223\u00A6\u4E28][\s|\uFF5C\u2502\u2503\u2223\u00A6\u4E28]*DSML[^>]*>/gi,
    '',
  );
  s = s.replace(DSML_BLOCK, '');
  return s.trim();
}

/**
 * Splits a model reply into sequential speech beats.
 * Each beat carries `{ text, mood, move? }`, preserving per-paragraph `[mood]`
 * and `[move:...]` cues while auto-splitting long paragraphs into bite-sized bubbles.
 */
export function speechBeats(rawText, { maxChars = DEFAULT_MAX_CHARS } = {}) {
  if (typeof rawText !== 'string') return [];
  const normalized = sanitizeSpeech(rawText).replace(/\r\n?/g, '\n').trim();
  if (!normalized) return [];

  const paragraphs = normalized.split(/\n+/).map(p => p.trim()).filter(Boolean);
  const beats = [];
  let lastMood = 'calm';

  for (const para of paragraphs) {
    const hasExplicitMood = /^\[(joy|curious|calm|sad|blush|wave)\]\s*/.test(para);
    const parsed = presentation(para);
    const mood = hasExplicitMood ? parsed.mood : lastMood;
    lastMood = mood;
    const chunks = splitParagraph(parsed.text, maxChars);
    chunks.forEach((chunk, index) => {
      const beat = { mood, text: chunk };
      if (index === 0 && parsed.act) beat.act = parsed.act;
      if (index === 0 && parsed.move) beat.move = parsed.move;
      beats.push(beat);
    });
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
