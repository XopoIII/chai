# Copilot не работает в вашем регионе

[English](../copilot-not-available-in-your-location.md) · Русский

GitHub Copilot отвечает `403 forbidden: access denied` на `api.githubcopilot.com` или
`Copilot is not available in your location`, когда IDE обменивает токен на `api.github.com`.
Оба ответа — 403 от сети, которую GitHub не обслуживает. Сам сайт GitHub при этом работает,
поэтому поломка выглядит как баг Copilot, хотя это не он.

## Кто владеет сообщением

| Что вы видите | Слой | Кто может исправить |
| --- | --- | --- |
| `403 forbidden: access denied` от chat API | страна, из которой уходит запрос | relay в поддерживаемой стране |
| `Copilot is not available in your location` при входе | то же | то же |
| `Copilot is not enabled for this account` | тариф | план GitHub или организация |
| Лимит или сообщение о месте (seat) | тариф | тариф или время |

`github.com` остаётся прямым: направляются только хосты API, поэтому просмотр и git не
затронуты.

## Подтвердить слой

```sh
chipai probe https://api.githubcopilot.com     # статус через прокси
chipai doctor                                  # relay, uplink, DNS, служба
```

Работающая страница `github.com` и `403` от Copilot API — это точная форма блокировки по
расположению: один хост обслуживается, другой нет.

## Что делает chipai

- Направляет только Copilot API: `api.github.com`, `api.githubcopilot.com`,
  `api.individual.githubcopilot.com` и `copilot-proxy.githubusercontent.com`.
- Оставляет `github.com` на прямом пути, поэтому сайт, git и уже работающий обмен токена не
  трогаются.
- Оставляет TLS сквозным: клиент сам выполняет рукопожатие с настоящим именем, сертификат
  не устанавливается.

## Чего он не может

- Включить Copilot на аккаунте или в организации, где его нет.
- Сменить страну, записанную в аккаунте GitHub.
- Обойти seat, оплату или политику организации.

## Установка

```sh
curl -fsSL https://github.com/XopoIII/chipai/releases/latest/download/install.sh | sh
```

`chipai install` пишет службу и DNS-правила, затем делает один живой запрос и называет слой,
который отказал. См. [comparison](comparison.md) и [relays](relays.md).
