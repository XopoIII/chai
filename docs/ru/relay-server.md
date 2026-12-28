# Свой сервер-релей

[English](../relay-server.md) · Русский

Релей — это TLS/SNI passthrough, а не VPN и не MITM-прокси. chai открывает TCP-соединение
к вашему серверу на порт 443, отправляет TLS-рукопожатие с настоящим именем хоста, а сервер
пересылает байты по адресу, полученному из этого имени. Сертификат остаётся сквозным, поэтому
серверу не нужен закрытый ключ и он не может читать или менять HTTPS-трафик.

Это руководство описывает небольшой VPS на Ubuntu/Debian с модулем `stream` в nginx, а
также необязательный туннель для выхода в интернет и настройку `relay_rotate` на случай,
когда Google отклоняет адрес VPS по региону. Про модель релеев, списки кандидатов и
30-минутный карантин читайте в [релеях](relays.md). Клиентская служба описана в
[службе](service.md).

## Требования

- Публичный IPv4-адрес и root-доступ по SSH к VPS.
- Входящий TCP 443 разрешён, и тот же порт доступен для исходящих соединений с VPS.
- SSH-порт для администрирования; не публикуйте наружу прокси или SOCKS-порт.
- DNS-резолвер на VPS, который умеет разрешать целевые имена.
- Чистая сеть выхода. Поддерживаемой страны в базе GeoIP недостаточно: Google может
  отклонить датацентровый ASN или уже помеченный префикс с
  `400 User location is not supported for the API use`, хотя обычный IP-сервис показывает
  поддерживаемую страну.

## Быстрая установка помощниками

В репозитории есть небольшой набор в [`scripts/relay-server`](../../scripts/relay-server),
который устанавливает ту же конфигурацию nginx stream без ручного копирования.

На VPS релея:

```sh
git clone https://github.com/XopoIII/chai
cd chai
sudo ./scripts/relay-server/install.sh --dry-run
sudo ./scripts/relay-server/install.sh
```

Установщик при необходимости ставит nginx и модуль stream, записывает
`/etc/nginx/chai-relay.conf` из шаблона, добавляет строку include в
`/etc/nginx/nginx.conf`, проверяет и перезагружает nginx и печатает IP релея с командами
для машины с chai. Файрвол он не меняет: если UFW включён, выполните
`sudo ufw allow 443/tcp` сами. Резервные копии заменённых конфигов лежат в
`/var/backups/chai-relay`.

После обновления chai повторно запустите `sudo ./scripts/relay-server/install.sh`,
чтобы обновить управляемый allowlist, если релиз добавил маршрутизируемое имя: прежний
конфиг сохраняется в резервную копию, а nginx проверяется и перезагружается.

Полезные команды:

```sh
sudo ./scripts/relay-server/install.sh --status   # состояние конфига, include и порта 443
sudo ./scripts/relay-server/install.sh --uninstall # удалить конфиг, include и WARP-помощник
sudo ./scripts/relay-server/install.sh --egress warp # добавить необязательный WARP-выход
```

Необязательный WARP-скрипт (`warp.sh`) использует интерфейс `chai-warp`, таблицу
`10100`, метку `0x101` и таблицу nftables `chai_relay_warp`; его эндпоинты лежат в
`/etc/chai-relay/warp/endpoints`. Через WireGuard идёт только TCP/443 worker-процессов
nginx. Проверить его: `sudo ./scripts/relay-server/warp.sh status`, сменить выход:
`sudo ./scripts/relay-server/warp.sh rotate`, удалить:
`sudo ./scripts/relay-server/warp.sh uninstall`. Если ближайший выход WARP отклоняют,
передайте другой эндпоинт через `--endpoint HOST:PORT` или добавьте несколько строк в
`endpoints`; смена перебирает их по кругу. Публичные NAT64-шлюзы — сторонние сервисы со
своими правилами, надёжнее свой туннель или чистая сеть VPS.

На машине, где работает chai, после добавления адреса релея создайте отдельный ключ
смены выхода помощником:

```sh
sudo ./scripts/relay-server/setup-rotation.sh --relay-ip RELAY_IP
```

Он создаёт ключ, доступный только root, обновляет `relay_rotate =` в системном конфиге
chai, если конфиг есть, и печатает строку forced command для добавления в
`/root/.ssh/authorized_keys` на VPS релея. Скопируйте эту строку на VPS, проверьте
напечатанную команду `status` и перезапустите службу chai. Ручные инструкции ниже
разбирают каждую часть подробно.

## Шаги

1. Установите nginx с модулем `stream` и откройте только TCP 443:
   ```sh
   sudo apt-get update
   sudo apt-get install -y nginx libnginx-mod-stream curl
   sudo ufw allow 443/tcp
   ```
   Проверьте, что модуль `stream` доступен:
   ```sh
   nginx -V 2>&1 | tr ' ' '\n' | grep stream
   ls /etc/nginx/modules-enabled/
   ```
   В Ubuntu пакет кладёт `50-mod-stream.conf` с модулем. Если модуль подключается вручную,
   оставьте `load_module modules/ngx_stream_module.so;` перед блоком `stream`.

2. Один раз добавьте include в `/etc/nginx/nginx.conf` вне блока `http { ... }`:
   ```nginx
   include /etc/nginx/stream-enabled/*.conf;
   ```
   Создайте `/etc/nginx/stream-enabled/` и файл
   `/etc/nginx/stream-enabled/chai-relay.conf` со списком разрешённых имён и отказом по
   умолчанию. Пересылаться должны только имена, которые маршрутизирует chai; неизвестный
   SNI не должен превращать сервер в открытый прокси:
   ```nginx
   stream {
       # Резолвер VPS. systemd-resolved слушает 127.0.0.53; замените адрес, если
       # пакет не установлен. ipv6=off оставляет выход по IPv4.
       resolver 127.0.0.53 valid=60s ipv6=off;
       resolver_timeout 5s;

       map $ssl_preread_server_name $chai_target {
           default "";
           ~*^(.+\.)?google\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?google$ $ssl_preread_server_name;
           ~*^(.+\.)?googleapis\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?gstatic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?google\.dev$ $ssl_preread_server_name;
           ~*^(.+\.)?googleusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?ai\.studio$ $ssl_preread_server_name;
           ~*^(.+\.)?deepmind\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?openai\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?chatgpt\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?oaistatic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?oaiusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?sora\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?anthropic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?claude\.ai$ $ssl_preread_server_name;
           ~*^(.+\.)?claude\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?github\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?githubcopilot\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?githubusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?microsoft\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?microsoft$ $ssl_preread_server_name;
           ~*^(.+\.)?bing\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?copilot\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?grok\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?x\.ai$ $ssl_preread_server_name;
           ~*^(.+\.)?antigravity\.google$ $ssl_preread_server_name;
           ~*^(.+\.)?flowmusic\.app$ $ssl_preread_server_name;
           ~*^(.+\.)?producer\.ai$ $ssl_preread_server_name;
       }

       map $chai_target $chai_upstream {
           default $chai_target:443;
           "" 127.0.0.1:9;
       }

       server {
           listen 443;
           ssl_preread on;
           proxy_pass $chai_upstream;
           proxy_connect_timeout 10s;
           proxy_timeout 300s;
           proxy_socket_keepalive on;
           access_log off;
       }
   }
   ```
   Цель `127.0.0.1:9` заставляет nginx закрыть соединение с неизвестным SNI вместо
   пересылки. Адреса в `resolver` должны быть доступны с VPS; если systemd-resolved не
   используется, замените `127.0.0.53` на DNS-сервер VPS. Не включайте терминацию TLS,
   подменный сертификат или HTTP `proxy_pass` для этого релея.

3. Проверьте и перезагрузите nginx, затем проверьте порт и резолвер VPS:
   ```sh
   sudo nginx -t
   sudo systemctl reload nginx
   ss -tlnp | grep ':443'
   getent ahosts daily-cloudcode-pa.googleapis.com
   ```

4. Проверьте с рабочей машины прямым TLS-запросом и добавьте адрес в chai:
   ```sh
   curl --resolve daily-cloudcode-pa.googleapis.com:443:RELAY_IP \
     -sS -o /dev/null -w '%{http_code} %{remote_ip}\n' \
     https://daily-cloudcode-pa.googleapis.com/
   chai relay check RELAY_IP
   chai relay add RELAY_IP
   chai check
   ```
   `curl` обычно отвечает `404` или `401` без OAuth-токена; это доказывает TLS и
   passthrough, но не право на модели. `chai relay check` проверяет все маршрутизируемые
   поверхности. `chai check` запускает `agy models`; он не доказывает, что настоящая
   генерация Gemini разрешена, поэтому проверьте и запрос через службу:
   ```sh
   agy --model gemini-4-neon-high -p "Ответь ровно OK" --print-timeout 25s
   ```
   Ожидается `OK`. Если здесь возникает `400 User location is not supported for the API use`,
   а TLS-проверки проходят, отклонён выход VPS, а не конфигурация nginx.

5. Держите сервер минимальным. Не запускайте кеширующие прокси, не открывайте рекурсию DNS
   и не пересылайте произвольные имена. Закройте файрволом все порты, кроме SSH и 443.
   Храните конфиг в системе контроля версий или резервной копии; строка `relay =` остаётся
   рабочей, пока жив IP и актуален список разрешённых имён.

## Когда релей отклоняют по региону

`400 User location is not supported for the API use` API принимает решение по адресу
выхода. Это не исправляется сменой DNS, браузера, cookies или локального патча. Сначала
проверьте сам VPS:

```sh
ssh root@RELAY_IP 'curl -4 -sS -o /dev/null -w "v4 %{http_code} %{remote_ip}\n" https://daily-cloudcode-pa.googleapis.com/; curl -6 -sS -o /dev/null -w "v6 %{http_code} %{remote_ip}\n" https://daily-cloudcode-pa.googleapis.com/'
```

И IPv4, и IPv6 одного и того же VPS могут быть отклонены, даже если адрес находится в
поддерживаемой стране. Замена IP внутри того же ASN или `/24` не гарантирует результат;
просите у провайдера другую подсеть/ASN или переходите к провайдеру с рабочим выходом.
Свежий выход через WARP или туннель меняет адрес без замены VPS, но адреса Cloudflare WARP
общие и могут быть помечены снова; чистый выход собственного VPS — самое стабильное
долгосрочное решение.

### Где взять чистый выход

Сам адрес relay — это не адрес выхода: Google видит, откуда исходящее соединение relay
выходит в сеть. Нужен один стабильный адрес в поддерживаемой стране, проверенный реальным
запросом генерации, а не только TLS.

- **Второй VPS в поддерживаемой стране.** Самый предсказуемый вариант: небольшой сервер
  с выделенным IPv4 у провайдера вроде Hetzner, Vultr, DigitalOcean, Linode или Oracle
  Cloud. Лучше выбирать ASN, диапазоны которого Google ещё не помечает; проверьте адрес
  через `agy` до перевода трафика.
- **Статический residential/ISP-прокси в поддерживаемой стране.** Дороже, но его диапазоны
  реже считаются общим пулом дата-центров или VPN. Используйте статический исходящий
  endpoint, а не ротацию прокси на каждый запрос, и пропускайте через него только HTTPS
  worker-процессов nginx.
- **WireGuard exit node в доверенной сети поддерживаемой страны.** Домашний роутер,
  небольшая машина за ISP поддерживаемой страны или Tailscale/ZeroTier в роли exit node
  дают стабильный выход без публичного IP VPS.
- **Не общие пулы WARP и бесплатных VPN.** Cloudflare WARP и похожие общие выходы
  вращаются внутри небольшого уже помеченного пула; новые endpoint'ы меняют адрес, но не
  репутацию ASN/диапазона.

Оставляйте `relay = RELAY_IP` неизменным, если меняется только выход: nginx на relay
проксирует трафик через новый туннель или прокси, а клиенты продолжают подключаться к тому
же адресу relay. Проверяйте новый путь реальным запросом, а не только TLS-пробой:

```sh
chai run --relay RELAY_IP -- -p "Reply with exactly: OK" --print-timeout 45s
```

`OK` означает, что выход принят; `400 User location is not supported for the API use`
означает, что новый адрес или диапазон всё ещё отклоняется.

### Пропустить через чистый туннель только nginx

Если нужно сохранить VPS и использовать чистый выход через туннель, пропускайте через
WireGuard-интерфейс только исходящие соединения worker-процессов nginx на TCP 443. Весь
остальной трафик VPS, включая SSH, DNS и обновления пакетов, должен оставаться на обычном
маршруте.

1. Установите `wireguard-tools` и создайте WireGuard-профиль туннеля (предпочтительнее
   чистый VPS или прокси; `wgcf` показан лишь как пример). Храните профиль только для root:
   ```sh
   sudo install -d -m 700 /etc/wireguard/warp
   ```
   Создайте WARP-профиль командами `wgcf register --accept-tos` и `wgcf generate`, затем
   положите параметры `Table = off`, адрес вроде `172.16.0.2/32`,
   `AllowedIPs = 0.0.0.0/0` и `Endpoint` пира в конфиг вроде
   `/etc/wireguard/chai-warp.conf`. Помощник называет интерфейс `chai-warp`, а файлы
   лежат в `/etc/chai-relay/warp/*`; в сниппетах ниже используются эти имена. Ближайший выход WARP по
   умолчанию тоже может быть отклонён; в этой установке использовались US-эндпоинты, и
   проверять их нужно через `agy`, а не считать рабочими заранее. Удалите строку `DNS =`
   из профиля, чтобы wg-quick не перезаписал резолвер VPS.
2. Помечайте только исходящие HTTPS-соединения nginx и направляйте их в туннель. Сначала
   проверьте UID worker-процесса (`id -u www-data`, обычно `33`):
   ```sh
   nft add table inet chai_relay_warp
   nft 'add chain inet chai_relay_warp output { type route hook output priority mangle; policy accept; }'
   nft 'add rule inet chai_relay_warp output meta skuid 33 tcp dport 443 meta mark set 0x101'
   nft 'add chain inet chai_relay_warp postrouting { type nat hook postrouting priority srcnat; policy accept; }'
   nft 'add rule inet chai_relay_warp postrouting oifname "chai-warp" snat ip to 172.16.0.2'
   ip route replace default dev chai-warp table 10100
   ip rule add fwmark 0x101 table 10100 priority 10100
   ```
   Именно хук `type route` в output заставляет метку пакета влиять на выбор маршрута.
   Держите правила в идемпотентном скрипте и восстанавливайте их при старте туннеля;
   проверьте, что запрос через nginx видит адрес туннеля, а прямой запрос с VPS — адрес VPS.

3. Перезапускайте nginx после смены туннеля, чтобы старые keepalive-соединения к upstream
   закрылись. Добавьте `systemctl try-restart --no-block nginx` в скрипт запуска туннеля или
   используйте systemd drop-in для `nginx.service`, чтобы он стартовал после юнита туннеля.

### Автоматическая смена через relay_rotate

Локальная служба chai может сама менять выход VPS, когда свежая строка лога сообщает об
отказе по региону или когда через активный настроенный релей не прошли два соединения.
Задайте `relay_rotate =` в конфиге службы (`/usr/local/etc/chai/config.conf` на macOS,
`/etc/chai/config.conf` на Linux):

```ini
relay_rotate = /usr/bin/ssh -i /usr/local/etc/chai/rotate_key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/Users/you/.ssh/known_hosts root@RELAY_IP rotate
```

Служба запускает команду с лимитом 25 секунд и паузой 20 секунд. При успехе настроенный
релей остаётся первым, а отметка «отложен» снимается; при ошибке срабатывает обычный
запасной путь через Smart DNS. Команда выполняется от имени службы, поэтому используйте
абсолютные пути и ключ, доступный для чтения только этой учётной записи.

Провайдерский upstream для Google-хостов может начать отвечать редиректом на captcha
вместо сайта. Клиент запускает `relay_rotate` только после регионального отказа или
неудачных соединений, но не после captcha-редиректа, поэтому дополнительно запустите
небольшой серверный таймер здоровья: раз в минуту проверяйте активного провайдера на
`gemini.google.com` (должен быть `200`, а не captcha-редирект),
`daily-cloudcode-pa.googleapis.com` и `aicode.googleapis.com` (оба отвечают `404` на `/`),
а при провале проверки меняйте upstream. Проверка корня доказывает доступность хоста, а не
регион модели: аутентифицированный отказ AICode/Mendel может прийти и при рабочем
`daily`, поэтому оставляйте и клиентский триггер по `aicode_fallback`. Хосты
OAuth оставляйте прямыми, если провайдер их не обслуживает. Пусть скрипт смены пишет
каждое решение через `logger -t chai-relay-upstream` (или в файл), а после смены сверяйте
на VPS через `ss -tnp`, что новые соединения Google действительно идут через выбранный
upstream, а не через старый жёстко заданный default в nginx.

На VPS создайте отдельный ключ, публичная половина которого ограничена forced command в
`/root/.ssh/authorized_keys`:

```text
command="/usr/local/sbin/chai-relay-warp-sshd.sh",no-port-forwarding,no-agent-forwarding,no-pty,no-X11-forwarding ssh-ed25519 AAAA... chai-relay-rotate
```

Forced command должен принимать только `status` для безопасной проверки выхода и `rotate`
для вызова скрипта смены. Скрипт смены должен использовать `flock`, запоминать текущий
IP выхода, добавлять его в ограниченный список плохих IP, переключать эндпоинт или
интерфейс туннеля, пока IP выхода не изменится, перезапускать nginx и печатать старый и
новый адреса. Сбрасывайте failed-состояние systemd перед каждым перезапуском
(`systemctl reset-failed`), опрашивайте туннель до появления нового IP выхода, а не читайте
его один раз, укладывайте всю смену в 25-секундный лимит команды и держите
`StartLimitIntervalSec=0` в drop-in для `wg-quick` и `nginx`: иначе частые перезапуски за
одну смену могут оставить оба юнита в `start-limit-hit`. Параллельный запуск должен
завершаться с ненулевым кодом: при нулевом локальная служба примет незавершённую смену за
успех. При неудаче верните прежний endpoint и поднимите юниты. Входящий в репозиторий
`scripts/relay-server/warp.sh` ставит именно такую настройку. Тогда локальная команда
`relay_rotate` оставляет тот же `relay = RELAY_IP` первым, а VPS меняет только свой
исходящий выход.

Не храните закрытый SSH-ключ в конфиге, доступном всем на чтение. Держите режим ключа
`600`, ограничьте forced command вспомогательным скриптом смены и проверьте безопасный
путь `status` до того, как полагаться на автоматическую смену. Если провайдер предлагает
чистый выделенный выход или другую подсеть, лучше выбрать его, а не общий туннель, который
может быть помечен снова.

Cloudflare WARP использует общий пул выходов, и его адреса могут отклоняться в нескольких
странах сразу; если ротация находит отклонённым каждый WARP-адрес, помечен сам пул, а не
сломан скрипт. В этом случае перенесите relay на чистый выделенный выход (другой VPS или
прокси в поддерживаемой стране), а не добавляйте новые WARP-endpoint'ы.

## Неполадки

| Симптом | Проверка | Что означает |
| --- | --- | --- |
| `chai relay check` возвращает `000`, таймаут или сброс | `nginx -t`, `ss -tlnp`, файрвол, резолвер, список SNI | TLS не завершился; проблема в nginx, порту 443, DNS или целевом имени |
| TLS-проба с VPS отвечает `404`, а `agy` даёт `400 User location is not supported` | проверьте настоящий запрос Gemini, а не только `agy models`; проверьте IPv4 и IPv6 VPS | TLS работает; API отклоняет адрес выхода по региону/ASN |
| Браузер не работает, а CLI работает | проверьте `chai web --dry-run` и группу доменов | В правилах DNS браузера или в списке имён релея нет нужного хоста |
| `403` на `claude.ai` в пробе | проверка браузера для выхода релея; повторите в странице | Это не всегда мёртвый релей; смотрите [релеи](relays.md) |
| `404` на корне API | нормально для некоторых API; проверьте имя хоста и путь | Это не отказ по региону |
| `502` от `127.0.0.1:8899` | лог локального прокси и проверка релея | Прокси не смог открыть соединение с релеем |
| Команда смены падает | права SSH-ключа, forced command в `authorized_keys`, команда `status`, лог смены на сервере, `systemctl is-active wg-quick@chai-warp nginx`, `wg show` | Служба переходит на Smart DNS после неудачной смены; `start-limit-hit` означает, что systemd заблокировал частый перезапуск |
| Смена проходит, но трафик всё ещё идёт через старый upstream | `ss -tnp` на VPS, map в nginx, который читает `proxy_pass` | Map для `proxy_pass` должен использовать изменённый адрес; жёсткий default делает смену бесполезной, а OAuth-хосты, исключённые в следующем map, нужно уводить напрямую до того, как их захватит regex Google |
| `agy` просит войти после сбоя | `chai check`, лог прокси, `status` на релее | Истёкший OAuth-токен не обновляется через сломанный релей, и клиент показывает экран входа; восстановите выход и откройте `agy` заново |

О клиентской конфигурации, выводе проверок и состоянии карантина читайте в
[релеях](relays.md), [неполадках](troubleshooting.md) и [проверке](verify.md).
