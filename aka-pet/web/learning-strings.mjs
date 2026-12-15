const labels = {
  zh: ['按资料保存','每日上限','免打扰','近期学习与观察','兴趣','关系','学习','待验证','已确认','本人明确表达','有证据支持','有争议','依据'],
  'zh-Hant': ['依資料儲存','每日上限','勿擾','近期學習與觀察','興趣','關係','學習','待驗證','已確認','本人明確表達','有證據支持','有爭議','依據'],
  en: ['Saved per profile','Daily limit','Quiet hours','Recent learning and observations','Interest','Relationship','Learning','Tentative','Established','Explicitly stated','Supported','Disputed','Sources'],
  ja: ['プロフィール別に保存','1日の上限','通知オフ','最近の学習と観察','興味','関係','学習','未確認','確認済み','本人が明言','裏付けあり','異論あり','根拠'],
  ko: ['프로필별 저장','하루 한도','방해 금지','최근 학습과 관찰','관심사','관계','학습','검토 중','확인됨','직접 표현','근거 있음','이견 있음','출처'],
  de: ['Pro Profil gespeichert','Tageslimit','Ruhezeit','Neue Erkenntnisse und Beobachtungen','Interesse','Beziehung','Lernen','Vorläufig','Bestätigt','Ausdrücklich genannt','Belegt','Umstritten','Quellen'],
  es: ['Por perfil','Límite diario','Horario de silencio','Aprendizaje y observaciones recientes','Interés','Relación','Aprendizaje','Provisional','Confirmado','Expreso','Respaldado','En disputa','Fuentes'],
  fr: ['Par profil','Limite par jour','Heures calmes','Observations et acquis récents','Intérêt','Relation','Apprentissage','Provisoire','Confirmé','Explicite','Étayé','Contesté','Sources'],
  it: ['Per profilo','Limite giornaliero','Silenzio','Osservazioni e apprendimenti recenti','Interesse','Relazione','Apprendimento','Da verificare','Confermato','Esplicito','Documentato','Contestato','Fonti'],
  pt: ['Por perfil','Limite diário','Horário de silêncio','Aprendizados e observações recentes','Interesse','Relacionamento','Aprendizado','Provisório','Confirmado','Explícito','Fundamentado','Contestado','Fontes'],
  ru: ['В профиле','Лимит в день','Тихие часы','Недавние выводы и наблюдения','Интерес','Отношения','Обучение','Гипотеза','Подтверждено','Сказано прямо','Есть основания','Оспаривается','Источники'],
};
export function learningLabels(lang) {
  const key = /^zh-(TW|HK|MO|Hant)/i.test(lang) ? 'zh-Hant' : lang.split('-')[0];
  const [persist, limit, quiet, title, interest, relationship, learning, candidate, established,
    explicit, supported, disputed, sources] = labels[key] ?? labels.en;
  return {persist, limit, quiet, title, interest, relationship, learning, candidate, established,
    explicit, supported, disputed, sources};
}
