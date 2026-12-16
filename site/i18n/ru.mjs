// Russian interface strings for the documentation site. This is a translation mirror of
// `en.mjs`: a language is named in its own language, and navigation labels are part of the
// translated text, not of the code.
export const ru = {
  localeLabel: 'Русский',
  groups: {
    start: 'Начало',
    region: 'В закрытом регионе',
    guides: 'Руководства',
    reference: 'Справочник',
    troubleshooting: 'Диагностика',
    releases: 'Выпуски',
    blog: 'Блог',
  },
  pages: {
    overview: 'Обзор',
    docs: 'Документация',
    'antigravity-in-russia': 'Antigravity в России',
    'antigravity-not-available-in-your-country': 'Недоступно в вашей стране',
    'gemini-in-russia': 'Gemini в России',
    'claude-not-available-in-your-country': 'Claude недоступен в вашей стране',
    'chatgpt-not-available-in-your-country': 'ChatGPT недоступен в вашей стране',
    'copilot-not-available-in-your-location': 'Copilot недоступен в вашем регионе',
    'grok-not-available-in-your-region': 'Grok недоступен в вашем регионе',
    comparison: 'Сравнение',
    'antigravity-errors': 'Индекс ошибок',
    verify: 'Проверка настройки',
    faq: 'Вопросы и ответы',
    'browser-web': 'Браузер',
    service: 'Служба',
    relays: 'Релеи',
    'relay-server': 'Свой сервер-релей',
    homebrew: 'Homebrew',
    patch: 'Патч',
    tooling: 'Инструменты',
    json: 'JSON',
    troubleshooting: 'Неполадки',
    releases: 'Заметки о выпуске',
    blog: 'Блог',
  },
  descriptions: {
    docs: 'Оглавление документации: неполадки, релеи, служба, патч, доступ из браузера, Homebrew, инструменты и формы JSON.',
    releases: 'Все выпуски chai, от новых к старым.',
    blog: 'Ошибки, которые ищут в поиске, и что на самом деле их исправляет.',
    'antigravity-in-russia':
      'России нет в списке поддерживаемых стран Antigravity. Какой отказ про сеть, какой про аккаунт и что chai может и чего не может изменить.',
    'antigravity-not-available-in-your-country':
      'Antigravity пишет, что сервис недоступен в вашей стране, или API отвечает 400. Какое из четырёх сообщений про сеть, а какое про аккаунт.',
    'gemini-in-russia':
      'Gemini, AI Studio и API отвечают независимо. Как работает путь через браузер, почему его обходит безопасный DNS и что исправит только аккаунт.',
    'claude-not-available-in-your-country':
      'Claude отказывает до чтения запроса. Какой отказ про сеть, какой про аккаунт и что меняет relay.',
    'chatgpt-not-available-in-your-country':
      'ChatGPT пишет, что сервис недоступен в вашей стране, или вход зацикливается на auth.openai.com. Слой, хосты и то, чего relay не исправит.',
    'copilot-not-available-in-your-location':
      '403 forbidden: access denied или Copilot is not available in your location. Заблокированы только хосты API, а github.com остаётся прямым.',
    'grok-not-available-in-your-region':
      '403 This service is not available in your region от grok.com и API. Слой, хосты и команда проверки.',
    comparison:
      'chai, инструменты с патчем и Smart DNS, полный VPN и ручной файл hosts: охват, TLS, откат и то, чего не меняет ни один из них.',
    'relay-server':
      'Свой VPS-релей для chai: stream passthrough в nginx, список имён, чистый туннель выхода и автоматический relay_rotate.',
    'antigravity-errors':
      'Все отказы Antigravity одной таблицей, по слоям: сеть, локальная сборка, аккаунт или квота.',
    verify:
      'Пять команд, которые превращают «не работает» в название слоя, и как читать каждую строку chai status.',
    faq:
      'VPN ли это, читает ли трафик, меняет ли аккаунт, бесплатно ли: короткие ответы на самые первые вопросы.',
  },
  labels: {
    allPosts: 'Все статьи',
  },
  noPosts: 'Пока нет статей.',
};
