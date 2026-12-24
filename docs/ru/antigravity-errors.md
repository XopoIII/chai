# Индекс ошибок

[English](../antigravity-errors.md) · Русский

Каждое сообщение ниже приходит со своего слоя. Слой решает, кто может его исправить:
сетевой путь, локальная сборка, аккаунт или квота. Исправление не того слоя — причина
того, что люди переустанавливают Antigravity, меняют релей и видят ту же строку.

| Сообщение | Слой | Первый шаг |
| --- | --- | --- |
| `400 User location is not supported for the API use` | сеть / аккаунт | релей выходит из страны, которую API не обслуживает: [читать](blog/user-location-not-supported.md); если несколько релеев из поддерживаемых стран дают тот же `400`, проверьте страну аккаунта |
| `Your location is not eligible for this service`, `Detected location: RU` | сеть / аккаунт | отказ пришёл внутри TLS-туннеля от страны выхода релея; `chai check` сообщает `region`, а служба откладывает релей |
| `Your current account is not eligible` | аккаунт | решение принимает страна аккаунта: [читать](blog/account-not-eligible.md) |
| `#3501`, `You do not have a valid license`, `SUBSCRIPTION_REQUIRED` | аккаунт / лицензия | проверьте подписку или доступ аккаунта: [читать](blog/antigravity-3501.md) |
| `eligible paid billing account in a supported region`, `disallowed by organization policy` | аккаунт / проект | у проекта Google Cloud в этой сессии нет активного биллинга или его политика запрещает модель; смените аккаунт или проект либо измените политику проекта в Google Cloud |
| `The requested model is not available for this account`, `MODEL_NOT_AVAILABLE_FOR_ACCOUNT` | аккаунт / план | план аккаунта или рабочего пространства не включает эту модель; выберите другую модель или смените план, а `chai check` сообщает `account` |
| `Your organization's prepaid balance is insufficient`, `Organization prepaid wallet is empty` | аккаунт / биллинг | предоплаченные AI-кредиты организации закончились; попросите администратора пополнить баланс, а `chai check` сообщает `account` |
| `The request timed out waiting for a response from the server` | сеть / временно | повторите запрос; CLI считает этот таймаут повторяемым, а `chai check` сообщает `timeout` |
| `Unable to establish a secure connection due to a TLS certificate error` | сеть / локальное доверие | клиент отклонил сертификат; проверьте системные часы, корпоративный перехватывающий прокси и хранилище сертификатов ОС; `chai check` сообщает `tls`, а chai никогда не терминирует TLS |
| `Verification Required`, `not eligible for Gemini Code Assist` | аккаунт | подтвердите аккаунт Google или используйте другой |
| `Quota exceeded`, `Rate limit exceeded`, `Quota limit reached`, `You've reached your quota limit`, `You've reached your <plan> <limit>`, `Out of AI credits`, `Your AI credits balance is too low to continue`, `Upgrade to keep going`, `Upgrade to a Google AI plan for higher usage limits` | квота | дождитесь сброса лимита, выберите другую модель или откройте `/upgrade` для плана аккаунта; релей или патч не меняют план аккаунта |
| `The message size (N bytes) exceeds L MB limit` | лимиты / запрос | начните новый чат или сократите переписку; путь работает, а `chai check` сообщает `message-size` |
| `NOT_FOUND (code 404)`, `Requested entity was not found`, `The requested model was not found` | сервер / временно | повторите или выберите другую модель; промах шарда, кэша или модели — не сбой релея (`not-found`) |
| `LoadCodeAssist response has no paid tier`, `plans of the unified session: 0 listed` | аккаунт / план | у аккаунта нет плана или оплаченного тарифа для этой поверхности; используйте нужный аккаунт или смените план |
| `Agent execution terminated due to error` | клиент | найдите шаг, который упал: [читать](blog/agent-execution-terminated.md) |
| `No models available` | смешанный | три причины, один симптом: [читать](blog/no-models-available.md) |
| Список моделей пуст после обновления | локальная сборка | [читать](blog/no-models-after-update.md) |
| `The file was not modified` | клиент | [читать](blog/antigravity-file-not-modified.md) |
| Таймаут проверки `TLS` | сеть | [читать](blog/tls-verification-timeout.md) |
| `502 Bad Gateway` от `127.0.0.1:8899` | сеть, локально | прокси не смог открыть релей: [читать](blog/agent-execution-terminated.md) |
| Страница в браузере не грузится, а CLI работает | сеть, браузер | [читать](blog/relay-no-browser-answer.md) |
| `No DoH provider answered` | сеть | [читать](blog/no-doh-provider-answered.md) |
| Wi-Fi работает, мобильный оператор нет | сеть | [читать](blog/mobile-carriers.md) |
| В WSL всё падает, в Windows работает | сеть, WSL | [читать](blog/antigravity-wsl2.md) |

## Три вопроса, которые определяют слой

1. **Проходит ли `chai check`?** Он делает настоящий запрос `agy models` через прокси.
   Если проходит, сетевой путь и запрос к модели работают, а сбой в клиенте — это вызов
   инструмента или локальный шаг.
2. **Чему равен `class`?** `region` означает, что адрес отвергли и отложили (или служба
   запускает `relay_rotate =`, чтобы сменить выход VPS), `unpatched` — что локальная сборка
   всё ещё несёт проверку, `quota` — что релей в порядке, а аккаунт упёрся в лимит.
3. **Тот же аккаунт работает из другой сети?** Если да, слой — сеть. Если нет, слой —
   аккаунт, и никакой локальный инструмент его не сдвинет.

## Чего не исправляет переустановка

Удаление и повторная установка Antigravity возвращают ту же клиентскую проверку и тот же
аккаунт при входе. Это разумный шаг для повреждённой сборки и пустая трата времени для
сообщения, которое называет страну, лицензию или квоту.

## Как собрать отчёт

`chai support --report` записывает `chai-support.json`: состояние службы, счётчики
релеев, отметку модели и окружение, где значения прокси сведены к `set` или `unset`. В нём
нет токенов, промптов и логов, поэтому его безопасно прикладывать к обращению. Формы всех
JSON-полей — в разделе [JSON](json.md).
