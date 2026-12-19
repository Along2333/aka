import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SUPPORTED_LANGS, resolveLocale, strings } from '../web/strings.mjs';
import { LANGUAGE_NATIVE_NAMES, translateText } from '../web/i18n.mjs';
import UI_STRINGS from '../web/ui-strings.mjs';
import { PERSONA_IDS, getSeedPersona, listSeedPersonas } from '../web/personas.mjs';

test('eleven locales resolve consistently and have labels', () => {
  assert.equal(SUPPORTED_LANGS.length, 11);
  assert.equal(resolveLocale('zh-TW'), 'zh-Hant');
  assert.equal(resolveLocale('es-MX'), 'es-419');
  assert.equal(resolveLocale('pt-PT'), 'pt-BR');
  assert.equal(resolveLocale('fr-CA'), 'fr');
  assert.equal(resolveLocale('xx'), 'en');
  for (const lang of SUPPORTED_LANGS) {
    assert.ok(LANGUAGE_NATIVE_NAMES[lang]?.trim());
    for (const label of Object.values(strings(lang))) assert.ok(label?.trim());
    assert.equal(
      translateText(lang, '对话'),
      lang === 'zh' ? '对话' : UI_STRINGS[lang]['对话']
    );
  }
});

test('ui translation tables cover every source key and preserve placeholders', () => {
  const keys = Object.keys(UI_STRINGS.en).sort();
  assert.ok(keys.length >= 300);
  const placeholders = value => [...value.matchAll(/\{\d+\}/g)].map(m => m[0]).sort();
  for (const lang of SUPPORTED_LANGS.filter(code => code !== 'zh')) {
    assert.deepEqual(Object.keys(UI_STRINGS[lang]).sort(), keys);
    for (const key of keys) {
      assert.ok(UI_STRINGS[lang][key].trim(), `${lang}: ${key}`);
      assert.deepEqual(placeholders(UI_STRINGS[lang][key]), placeholders(key), `${lang}: ${key}`);
    }
  }
});

test('runtime templates substitute values after translation', () => {
  assert.equal(translateText('zh', '已连接 · gpt-4'), '已连接 · gpt-4');
  for (const lang of ['en', 'ja', 'zh-Hant']) {
    const out = translateText(lang, '已连接 · gpt-4');
    assert.match(out, /gpt-4/);
    assert.ok(!out.includes('{0}'));
    assert.notEqual(out, '已连接 · gpt-4');
  }
  assert.match(translateText('en', '保存失败：boom'), /boom/);
  assert.match(translateText('fr', '已保存并连接 · 资料 demo'), /demo/);
});

test('seed personas cover every locale and stay within the persona limit', () => {
  assert.deepEqual(PERSONA_IDS, ['aka', 'winter', 'whale']);
  for (const lang of SUPPORTED_LANGS) {
    const list = listSeedPersonas(lang);
    assert.equal(list.length, 3);
    for (const persona of list) {
      assert.ok(persona.name.trim());
      assert.ok(persona.summary.trim());
      assert.ok(persona.prompt.trim());
      assert.ok(persona.prompt.length <= 4096);
    }
    for (const id of PERSONA_IDS) assert.equal(getSeedPersona(id, lang).id, id);
  }
  assert.notEqual(listSeedPersonas('en')[0].prompt, listSeedPersonas('ja')[0].prompt);
});

import { companionLabels } from '../web/companion-strings.mjs';
test('companion settings and consent text are available in all locales',()=>{
  const seen=new Set();
  for(const lang of SUPPORTED_LANGS){
    const labels=companionLabels(lang);
    for(const [key,value] of Object.entries(labels))assert.ok(value?.trim(),lang+' '+key);
    assert.match(labels.note,/HTTPS/);
    seen.add(labels.title);
  }
  assert.equal(seen.size,SUPPORTED_LANGS.length);
});
