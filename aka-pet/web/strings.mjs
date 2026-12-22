export const LANGUAGE_NATIVE_NAMES = Object.freeze(Object.fromEntries([
  ['简体中文', 'zh'],
  ['繁體中文', 'zh-Hant'],
  ['English', 'en'],
  ['日本語', 'ja'],
  ['한국어', 'ko'],
  ['Français', 'fr'],
  ['Deutsch', 'de'],
  ['Español (Latinoamérica)', 'es-419'],
  ['Português (Brasil)', 'pt-BR'],
  ['Italiano', 'it'],
  ['Русский', 'ru'],
].map(([label, code]) => [code, label])));

export const SUPPORTED_LANGS = Object.keys(LANGUAGE_NATIVE_NAMES);

export function resolveLocale(raw) {
  const s = String(raw || '').trim();
  if (!s || s === 'auto') {
    const nav = typeof navigator !== 'undefined' ? navigator.language : 'en';
    return resolveLocale(nav || 'en');
  }
  if (/^zh-(TW|HK|MO|Hant)/i.test(s)) return 'zh-Hant';
  if (/^zh/i.test(s)) return 'zh';
  if (/^es/i.test(s)) return 'es-419';
  if (/^pt/i.test(s)) return 'pt-BR';
  const base = s.split('-')[0].toLowerCase();
  if (SUPPORTED_LANGS.includes(base)) return base;
  return 'en';
}

const labels = {
  zh: ['对话', '配置面板', '关闭', '发送', '表情', '添加图片', '语音输入', '和桌宠聊聊，或粘贴图片…', '请点击齿轮在「模型与连接」中配置模型。', '暂时无法回复，请检查模型配置。', '等待回复…'],
  'zh-Hant': ['對話', '設定面板', '關閉', '傳送', '表情', '加入圖片', '語音輸入', '和桌寵聊聊，或貼上圖片…', '請點擊齒輪在「模型與連線」中設定模型。', '暫時無法回覆，請檢查模型設定。', '等待回覆…'],
  en: ['Chat', 'Settings', 'Close', 'Send', 'Stickers', 'Attach image', 'Voice input', 'Talk to Dafeiyu, or paste an image…', 'Open Settings (gear) to configure a model.', 'No reply. Check the model settings.', 'Waiting for a reply…'],
  ja: ['会話', '設定', '閉じる', '送信', 'スタンプ', '画像を添付', '音声入力', '大肥魚と話す、または画像を貼り付け…', '歯車から「モデルと接続」でモデルを設定してください。', '応答がありません。モデル設定を確認してください。', '返答を待っています…'],
  ko: ['대화', '설정 패널', '닫기', '보내기', '스티커', '이미지 첨부', '음성 입력', '다페이위와 대화하거나 이미지를 붙여넣으세요…', '톱니바퀴를 눌러 모델 및 연결에서 모델을 설정하세요.', '응답할 수 없습니다. 모델 설정을 확인하세요.', '응답 대기 중…'],
  fr: ['Discuter', 'Paramètres', 'Fermer', 'Envoyer', 'Autocollants', 'Joindre une image', 'Saisie vocale', 'Parlez à Dafeiyu ou collez une image…', 'Ouvrez les paramètres (engrenage) pour configurer un modèle.', 'Aucune réponse. Vérifiez la configuration du modèle.', 'En attente de réponse…'],
  de: ['Chat', 'Einstellungen', 'Schließen', 'Senden', 'Sticker', 'Bild anhängen', 'Spracheingabe', 'Mit Dafeiyu sprechen oder ein Bild einfügen…', 'Öffne die Einstellungen (Zahnrad), um ein Modell einzurichten.', 'Keine Antwort. Bitte Modelleinstellungen prüfen.', 'Warte auf Antwort…'],
  'es-419': ['Chat', 'Configuración', 'Cerrar', 'Enviar', 'Stickers', 'Adjuntar imagen', 'Entrada de voz', 'Habla con Dafeiyu o pega una imagen…', 'Abre Configuración (engranaje) para configurar un modelo.', 'Sin respuesta. Revisa la configuración del modelo.', 'Esperando respuesta…'],
  'pt-BR': ['Conversa', 'Configurações', 'Fechar', 'Enviar', 'Figurinhas', 'Anexar imagem', 'Entrada de voz', 'Converse com Dafeiyu ou cole uma imagem…', 'Abra Configurações (engrenagem) para configurar um modelo.', 'Sem resposta. Verifique as configurações do modelo.', 'Aguardando resposta…'],
  it: ['Chat', 'Impostazioni', 'Chiudi', 'Invia', 'Sticker', 'Allega immagine', 'Input vocale', 'Parla con Dafeiyu o incolla un’immagine…', 'Apri Impostazioni (ingranaggio) per configurare un modello.', 'Nessuna risposta. Controlla la configurazione del modello.', 'In attesa di risposta…'],
  ru: ['Чат', 'Настройки', 'Закрыть', 'Отправить', 'Стикеры', 'Прикрепить изображение', 'Голосовой ввод', 'Поговорите с Дафэйюй или вставьте изображение…', 'Откройте настройки (шестерёнка), чтобы указать модель.', 'Нет ответа. Проверьте настройки модели.', 'Ожидание ответа…'],
};

export function strings(lang) {
  const key = resolveLocale(lang);
  const [chat, settings, close, submit, emoji, attach, mic, placeholder, offline, error, waiting] =
    labels[key] ?? labels.en;
  return { chat, settings, dismiss: close, fold: close, submit, emoji, attach, mic, placeholder, offline, error, waiting };
}
