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

// Prefix lookup keeps user names literal, including regex punctuation.
let catalog;
let root;
const nonempty = value => typeof value === 'string' && value.length > 0;

export function setStickers(items) {
  const source = Array.isArray(items) ? items : BUILTIN_STICKERS;
  catalog = source.filter(item => nonempty(item?.url) && nonempty(item.name));
  root = new Map();
  catalog.forEach((item, order) => {
    let branch = root;
    for (const char of item.name + ']') {
      if (!branch.has(char)) branch.set(char, new Map());
      branch = branch.get(char);
    }
    branch.entry = { sticker: item, order: branch.entry?.order ?? order };
  });
}
setStickers();

export function getStickers() {
  return catalog;
}

export function loadUserStickers(files) {
  const merged = new Map();
  for (const entry of BUILTIN_STICKERS) merged.set(entry.name, entry);
  if (Array.isArray(files)) {
    for (const file of files) {
      if (nonempty(file?.name) && nonempty(file.url)) {
        merged.set(file.name, { ...file, group: file.group || 'custom' });
      }
    }
  }
  setStickers(Array.from(merged.values()));
}

function lookup(value, start, typing) {
  let node = root;
  let best;
  for (let i = start + 1; i < value.length;) {
    const ch = String.fromCodePoint(value.codePointAt(i));
    node = node.get(ch);
    if (!node || (typing && i - start > 26)) break;
    if (node.entry && (!best || node.entry.order < best.order)) best = node.entry;
    if (typing && ch === ']') break;
    i += ch.length;
  }
  return best?.sticker;
}

function* split(value, typing) {
  let cursor = 0;
  for (let pos = value.indexOf('['); pos >= 0;) {
    const sticker = lookup(value, pos, typing);
    if (!sticker) {
      pos = value.indexOf('[', pos + 1);
      continue;
    }
    if (pos !== cursor) yield { kind: 'text', value: value.substring(cursor, pos) };
    const token = '[' + sticker.name + ']';
    yield { kind: 'sticker', sticker, token };
    cursor = pos + token.length;
    pos = value.indexOf('[', cursor);
  }
  if (cursor < value.length) yield { kind: 'text', value: value.substring(cursor) };
}

export function parseStickerSegments(text) {
  return Array.from(split(String(text ?? ''), false));
}

export function tokenizeTypingUnits(text) {
  const result = [];
  for (const part of split(String(text ?? ''), true)) {
    if (part.kind === 'sticker') result.push({ isSticker: true, token: part.token });
    else for (const token of part.value) result.push({ isSticker: false, token });
  }
  return result;
}

function thumbnail(doc, item) {
  const label = '[' + item.name + ']';
  return Object.assign(doc.createElement('img'), {
    alt: label, title: label, draggable: false, src: item.url,
  });
}

export function renderStickerFragment(text, doc = document) {
  const output = doc.createDocumentFragment();
  for (const part of split(String(text ?? ''), false)) {
    if (part.kind === 'text') output.append(part.value);
    else output.append(Object.assign(thumbnail(doc, part.sticker), { className: 'inline-sticker' }));
  }
  return output;
}

export function stickerButton(item, field, className, afterInsert) {
  const doc = field.ownerDocument;
  const image = thumbnail(doc, item);
  const button = Object.assign(doc.createElement('button'), {
    type: 'button', className, title: image.alt,
  });
  button.setAttribute('aria-label', item.name);
  button.append(image);
  button.onclick = () => {
    field.setRangeText(image.alt, field.selectionStart, field.selectionEnd, 'end');
    field.focus();
    afterInsert();
  };
  return button;
}
