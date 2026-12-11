# JSON-вывод

Пять команд говорят на JSON: `chipai status --json`, `chipai doctor --json`,
`chipai check --json`, `chipai probe --json` и `chipai support --report` (пишет
`chipai-support.json`). Они
существуют для скриптов, мониторинга и отчётов поддержки и никогда не содержат
токенов, промптов, имён аккаунтов или сырых логов.

## Стабильность

Каждый объект несёт `"schema": 1`. Новое поле может появиться в любой момент, и
потребитель обязан игнорировать неизвестное; номер схемы меняется только тогда,
когда существующее поле меняет смысл или исчезает. Порядок внутри массивов
повторяет экран и не является частью контракта, кроме мест, где порядок описан
явно.

## `chipai status --json`

```json
{"schema":1,"chipai":"0.18.0","service":{"installed":true,"active":true},
 "rows":[{"section":"NOW","level":"ok","name":"service","detail":"running · starts at boot"}]}
```

| Поле | Значение |
| --- | --- |
| `chipai` | версия бинарника, который ответил |
| `service.installed` | юнит службы существует |
| `service.active` | служба работает прямо сейчас |
| `rows[].section` | `NOW`, `TOOLS` или `FILES`, как на экране |
| `rows[].level` | `ok`, `warn` или `info`; та же отметка, что рисует экран |
| `rows[].name` | короткая метка: `service`, `proxy`, `browser`, `model`, `relay`, ... |
| `rows[].detail` | человеческая фраза рядом с меткой |

## `chipai doctor --json`

```json
{"schema":1,"checks":[{"name":"relay 45.91.138.24","ok":true,"detail":"TLS ok · HTTP 404 · 846 ms"}]}
```

| Поле | Значение |
| --- | --- |
| `checks[].name` | метка строки; у релеев содержит адрес |
| `checks[].ok` | false, когда строке нужно внимание; код выхода 1, если есть хоть одна |
| `checks[].detail` | что измерено, словами |

Доктор выходит с кодом 1, когда хотя бы одна строка `false`, поэтому им можно
гейтить скрипт, не разбирая текст.

## `chipai check --json`

```json
{"schema":1,"ok":true,"models":20,"code":0,"timed_out":false,
 "class":"ok","relay":"45.91.138.24","detail":"ok"}
```

| Поле | Значение |
| --- | --- |
| `ok` | запрос прошёл и перечислил хотя бы одну модель |
| `models` | сколько моделей перечислил CLI |
| `code` | код выхода `agy`, `-1` если он так и не завершился |
| `timed_out` | команда убита через 90 секунд |
| `class` | `ok`, `region`, `quota`, `auth`, `timeout`, `unpatched` или `http` |
| `relay` | адрес, который вёз запрос; пусто, если прокси не использовался |
| `detail` | одна фраза, называющая тот же класс |

`class` — поле, по которому стоит ветвиться: `region` значит, что релей плохой и
отложен, `unpatched` — что в локальной сборке остался гейт доступности, `quota` —
что релей в порядке.

## `chipai probe --json`

```json
{"schema":1,"url":"https://example.com/v1/models","via":"relay","http":401,
 "milliseconds":412,"bytes":45,"ok":true,"error":null,"note":null,"note_level":null}
```

| Поле | Значение |
| --- | --- |
| `url` | проверенный адрес без userinfo и query |
| `via` | `relay`, когда хост маршрутизируется, иначе `direct` |
| `http` | статус, который вернул сервер; `0`, если никто не ответил |
| `milliseconds` | полное время запроса |
| `bytes` | размер отброшенного тела |
| `ok` | сервер ответил; подходит любой статус, включая 4xx и 5xx |
| `error` | почему никто не ответил; `null`, если сервер ответил |
| `note` | почему проверка не пошла через прокси; `null`, если пошла |
| `note_level` | `warn`, когда прокси не слушает; `info` для URL `http://` |

`ok` — это не «запрос прошёл»: он значит, что путь его провёл и сервер ответил.
Решение смотрите в `http` и не повторяйте 4xx через другой релей.

## `chipai support --report`

Пишет `chipai-support.json` в текущий каталог.

```json
{"schema":1,"chipai":"0.18.0","os":"windows","arch":"x86_64",
 "service":{"installed":true,"active":true},
 "model":{"seconds_ago":120,"models":20},
 "config":{"relays":["45.91.138.24"],"hosts":["daily-cloudcode-pa.googleapis.com"],"smart_dns":true,"proxy_port":8899},
 "relays":[{"ip":"45.91.138.24","ok":2,"fail":0,"last_ms":829,"set_aside":false}],
 "quarantine":[],
 "environment":{"https_proxy":"unset","cloud_code_url":"https://daily-cloudcode-pa.googleapis.com"}}
```

| Поле | Значение |
| --- | --- |
| `model` | `null`, пока живая проверка не прошла; иначе возраст и число моделей |
| `config.relays` | адреса из конфига, а не найденные Smart DNS |
| `relays[].ok` / `fail` | счётчики реальных проверок; один успех отменяет один сбой |
| `relays[].last_ms` | последняя измеренная задержка, `0` если он не отвечал |
| `relays[].set_aside` | адрес в карантине после отказа по региону |
| `quarantine[].seconds_left` | сколько секунд до следующей попытки |
| `environment` | переменные прокси показываются как `set` или `unset`, без значения |

## Как читать

```sh
chipai status --json | jq -r '.rows[] | select(.name=="model") | .detail'
chipai doctor --json  | jq -e '[.checks[] | select(.ok|not)] | length == 0'
chipai check --json   | jq -e '.ok'
chipai probe https://example.com/ --json | jq -e '.ok'
```
