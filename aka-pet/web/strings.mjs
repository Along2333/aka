const labels = {
  zh: ['对话','配置面板','关闭','发送','表情','添加图片','语音输入','和桌宠聊聊，或粘贴图片…','请点击齿轮在「模型与连接」中配置模型。','暂时无法回复，请检查模型配置。','等待回复…'],
  'zh-Hant': ['對話','設定面板','關閉','傳送','表情','加入圖片','語音輸入','和桌寵聊聊，或貼上圖片…','請點擊齒輪在「模型與連線」中設定模型。','暫時無法回覆，請檢查模型設定。','等待回覆…'],
  en: ['Chat','Settings','Close','Send','Stickers','Attach image','Voice input','Talk to Aka, or paste an image…','Open Settings (gear) to configure a model.','No reply. Check the model settings.','Waiting for a reply…'],
  ja: ['会話','設定','閉じる','送信','スタンプ','画像を添付','音声入力','ペットと話す、または画像を貼り付け…','歯車からモデルを設定してください。','応答がありません。モデルの設定をご確認ください。','返答を待っています…'],
};
export function strings(lang) {
  const key = /^zh-(TW|HK|MO|Hant)/i.test(lang) ? 'zh-Hant' : lang.split('-')[0];
  const [chat, settings, close, submit, emoji, attach, mic, placeholder, offline, error, waiting] = labels[key] ?? labels.en;
  return { chat, settings, dismiss: close, fold: close, submit, emoji, attach, mic, placeholder, offline, error, waiting };
}
