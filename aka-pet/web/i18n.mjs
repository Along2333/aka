import { resolveLocale } from './strings.mjs';
import UI_STRINGS from './ui-strings.mjs';

export const LANGUAGE_NATIVE_NAMES = Object.freeze({
  zh: '简体中文',
  'zh-Hant': '繁體中文',
  en: 'English',
  ja: '日本語',
  ko: '한국어',
  fr: 'Français',
  de: 'Deutsch',
  'es-419': 'Español (Latinoamérica)',
  'pt-BR': 'Português (Brasil)',
  it: 'Italiano',
  ru: 'Русский',
});

const CJK = /[\u3400-\u9fff]/;
const ATTRS = ['placeholder', 'title', 'aria-label', 'alt'];
const SKIP_SELECTOR = 'script,style,noscript,code,pre,[data-i18n-skip]';
const compiled = new Map();
const escapeRegExp = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function compile(locale) {
  let entry = compiled.get(locale);
  if (entry) return entry;
  const table = UI_STRINGS[locale] || {};
  const exact = new Map();
  const templates = [];
  for (const [source, translated] of Object.entries(table)) {
    if (typeof translated !== 'string' || !translated) continue;
    if (/\{\d+\}/.test(source)) {
      let pattern = '';
      let last = 0;
      const order = [];
      for (const match of source.matchAll(/\{(\d+)\}/g)) {
        pattern += escapeRegExp(source.slice(last, match.index));
        pattern += '([\\s\\S]*?)';
        order.push(Number(match[1]));
        last = match.index + match[0].length;
      }
      pattern += escapeRegExp(source.slice(last));
      templates.push({ re: new RegExp(`^${pattern}$`), order, translated });
    } else {
      exact.set(source, translated);
    }
  }
  templates.sort((a, b) => b.re.source.length - a.re.source.length);
  entry = { exact, templates };
  compiled.set(locale, entry);
  return entry;
}

/** Translate a complete, whitespace-normalized UI string, including {0}/{1} runtime templates. */
export function translateText(rawLang, value) {
  if (typeof value !== 'string' || !value) return value;
  const locale = resolveLocale(rawLang);
  if (locale === 'zh') return value;
  const entry = compile(locale);
  const direct = entry.exact.get(value);
  if (direct !== undefined) return direct;
  if (!CJK.test(value)) return value;
  for (const template of entry.templates) {
    const match = template.re.exec(value);
    if (!match) continue;
    return template.translated.replace(/\{(\d+)\}/g, (_, rawIndex) => {
      const group = template.order.indexOf(Number(rawIndex));
      return group >= 0 ? match[group + 1] : '';
    });
  }
  return value;
}

function splitWhitespace(raw) {
  const match = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw);
  if (!match) return null;
  const core = match[2].replace(/\s+/g, ' ').trim();
  if (!core) return null;
  return { lead: match[1], core, trail: match[3] };
}

/**
 * Translate static and dynamically inserted DOM text without changing the model/user text inside
 * elements marked with data-i18n-skip. The translator keeps its own source records so switching the
 * language re-renders the same nodes in place (no reload required).
 */
export function startDomI18n(initialRawLanguage = 'auto', options = {}) {
  const doc = options.document || globalThis.document;
  if (!doc) throw new Error('document_required');
  const win = options.window || doc.defaultView || globalThis.window;
  const Observer = options.MutationObserver || win?.MutationObserver || globalThis.MutationObserver;
  let raw = initialRawLanguage || 'auto';
  let locale = resolveLocale(raw);
  const textRecords = new Map();
  const attrRecords = new Set();
  const attrByElement = new WeakMap();

  const setDocumentLanguage = () => {
    if (doc.documentElement) doc.documentElement.lang = locale === 'zh' ? 'zh-CN' : locale;
  };

  function processText(node) {
    if (!node || node.nodeType !== 3) return;
    const parent = node.parentElement;
    if (parent && parent.closest(SKIP_SELECTOR)) return;
    const current = node.nodeValue ?? '';
    const previous = textRecords.get(node);
    if (previous && current === previous.rendered) return;
    if (!CJK.test(current)) {
      if (previous) textRecords.delete(node);
      return;
    }
    const parts = splitWhitespace(current);
    if (!parts) return;
    const translated = translateText(locale, parts.core);
    const rendered = locale === 'zh' ? current : parts.lead + translated + parts.trail;
    if (rendered !== current) node.nodeValue = rendered;
    textRecords.set(node, {
      source: parts.core,
      lead: parts.lead,
      trail: parts.trail,
      rendered,
    });
  }

  function processAttr(el, attr) {
    if (!el || el.nodeType !== 1 || !el.hasAttribute(attr)) return;
    if (el.closest(SKIP_SELECTOR)) return;
    const current = el.getAttribute(attr) ?? '';
    let map = attrByElement.get(el);
    const previous = map?.get(attr);
    if (previous && current === previous.rendered) return;
    if (!CJK.test(current)) {
      if (previous) map.delete(attr);
      return;
    }
    const parts = splitWhitespace(current);
    if (!parts) return;
    const translated = translateText(locale, parts.core);
    const rendered = locale === 'zh' ? current : parts.lead + translated + parts.trail;
    if (rendered !== current) el.setAttribute(attr, rendered);
    if (!map) {
      map = new Map();
      attrByElement.set(el, map);
    }
    const record = previous || { el, attr };
    record.source = parts.core;
    record.lead = parts.lead;
    record.trail = parts.trail;
    record.rendered = rendered;
    map.set(attr, record);
    attrRecords.add(record);
  }

  function walk(root) {
    if (!root) return;
    if (root.nodeType === 3) {
      processText(root);
      return;
    }
    if (root.nodeType !== 1 && root.nodeType !== 9 && root.nodeType !== 11) return;
    if (root.nodeType === 1) {
      for (const attr of ATTRS) processAttr(root, attr);
    }
    const all = root.querySelectorAll ? root.querySelectorAll('*') : [];
    for (const el of all) {
      for (const attr of ATTRS) processAttr(el, attr);
    }
    if (!doc.createTreeWalker) return;
    const walker = doc.createTreeWalker(root, 4);
    let node;
    while ((node = walker.nextNode())) processText(node);
  }

  function setLanguage(nextRaw) {
    const next = nextRaw || 'auto';
    raw = next;
    const nextLocale = resolveLocale(next);
    if (nextLocale === locale) {
      setDocumentLanguage();
      return;
    }
    locale = nextLocale;
    setDocumentLanguage();
    for (const [node, record] of [...textRecords]) {
      if (!node.isConnected) continue;
      if (node.nodeValue !== record.rendered) {
        processText(node);
        continue;
      }
      if (node.parentElement?.closest(SKIP_SELECTOR)) continue;
      const translated = translateText(locale, record.source);
      const rendered = locale === 'zh'
        ? record.lead + record.source + record.trail
        : record.lead + translated + record.trail;
      if (rendered !== node.nodeValue) node.nodeValue = rendered;
      record.rendered = rendered;
    }
    for (const record of [...attrRecords]) {
      if (!record.el.isConnected) continue;
      const current = record.el.getAttribute(record.attr) ?? '';
      if (current !== record.rendered) {
        processAttr(record.el, record.attr);
        continue;
      }
      const translated = translateText(locale, record.source);
      const rendered = locale === 'zh'
        ? record.lead + record.source + record.trail
        : record.lead + translated + record.trail;
      if (rendered !== current) record.el.setAttribute(record.attr, rendered);
      record.rendered = rendered;
    }
  }

  setDocumentLanguage();
  walk(doc.documentElement);

  let observer = null;
  if (Observer && doc.documentElement) {
    observer = new Observer(records => {
      for (const record of records) {
        if (record.type === 'characterData') processText(record.target);
        else if (record.type === 'attributes') processAttr(record.target, record.attributeName);
        else if (record.type === 'childList') {
          for (const node of record.addedNodes) walk(node);
        }
      }
    });
    observer.observe(doc.documentElement, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ATTRS,
    });
  }

  return {
    get raw() { return raw; },
    get locale() { return locale; },
    setLanguage,
    translate(value) { return translateText(locale, value); },
    destroy() { observer?.disconnect(); observer = null; },
  };
}
