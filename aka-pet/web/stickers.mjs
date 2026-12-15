/**
 * Built-in inline chat stickers (`[表情名]`), rendered as inline images inside
 * speech bubbles and selectable from the composer sticker popover.
 */
export const BUILTIN_STICKER_NAMES = Object.freeze([
  '微笑', '偷笑', '破涕为笑', '捂脸', '狗头', '吃瓜',
  '比心', '贴贴', '星星眼', '加油', '打招呼', '暗中观察',
  '疑问', '委屈', '大哭', '生气', '惊恐', '裂开',
  '汗', '困', '墨镜', '奸笑', '敲木鱼', '菜狗',
]);

export const BUILTIN_STICKERS = Object.freeze(
  BUILTIN_STICKER_NAMES.map(name => ({
    name,
    group: 'qq-style',
    url: `stickers/qq-style/${encodeURIComponent(name)}.png`,
  })),
);

let stickerList = [...BUILTIN_STICKERS];
let stickerByToken = new Map(stickerList.map(s => [`[${s.name}]`, s]));
let stickerRegex = buildRegex(stickerList);

function buildRegex(list) {
  if (!list.length) return null;
  const escaped = list.map(s => s.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  return new RegExp(`\\[(?:${escaped.join('|')})\\]`, 'g');
}

export function getStickers() {
  return stickerList;
}

export function setStickers(list) {
  stickerList = Array.isArray(list)
    ? list.filter(s => s && typeof s.name === 'string' && typeof s.url === 'string' && s.name && s.url)
    : [...BUILTIN_STICKERS];
  stickerByToken = new Map(stickerList.map(s => [`[${s.name}]`, s]));
  stickerRegex = buildRegex(stickerList);
}

/**
 * Splits `text` into typing units where each known `[sticker]` token is kept
 * as a single atomic unit instead of individual characters.
 */
export function tokenizeTypingUnits(text) {
  const units = [];
  const str = String(text ?? '');
  let i = 0;
  while (i < str.length) {
    if (str[i] === '[' && stickerByToken.size) {
      const close = str.indexOf(']', i + 1);
      if (close > i + 1 && close - i <= 26) {
        const token = str.slice(i, close + 1);
        if (stickerByToken.has(token)) {
          units.push({ token, isSticker: true });
          i = close + 1;
          continue;
        }
      }
    }
    const cp = str.codePointAt(i);
    const len = cp !== undefined && cp > 0xffff ? 2 : 1;
    units.push({ token: str.slice(i, i + len), isSticker: false });
    i += len;
  }
  return units;
}

/**
 * Splits `text` into plain text and sticker segments for rendering.
 */
export function parseStickerSegments(text) {
  const str = String(text ?? '');
  if (!str) return [];
  if (!stickerRegex) return [{ kind: 'text', value: str }];
  stickerRegex.lastIndex = 0;
  const segments = [];
  let last = 0;
  for (const m of str.matchAll(stickerRegex)) {
    const sticker = stickerByToken.get(m[0]);
    if (!sticker) continue;
    if (m.index > last) segments.push({ kind: 'text', value: str.slice(last, m.index) });
    segments.push({ kind: 'sticker', token: m[0], sticker });
    last = m.index + m[0].length;
  }
  if (last < str.length) segments.push({ kind: 'text', value: str.slice(last) });
  return segments;
}

/**
 * Renders `text` into a DocumentFragment with known `[name]` tokens replaced by
 * inline `<img>` elements.
 */
export function renderStickerFragment(text, doc = document) {
  const frag = doc.createDocumentFragment();
  for (const seg of parseStickerSegments(text)) {
    if (seg.kind === 'text') {
      frag.append(seg.value);
    } else {
      const img = doc.createElement('img');
      img.className = 'inline-sticker';
      img.src = seg.sticker.url;
      img.alt = seg.token;
      img.title = seg.token;
      img.draggable = false;
      frag.append(img);
    }
  }
  return frag;
}
