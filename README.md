# chai

Одна команда для запуска Google Antigravity CLI (`agy`) без системного VPN,
без правок `/etc/hosts`, `/etc/resolver` и `~/.zshenv`. macOS, Linux, Windows.

`chai` поднимает локальный HTTP CONNECT-прокси как дочерний процесс, гонит через
него только хосты модели и запускает `agy` в том же терминале. Вышел из `agy` —
прокси исчез. Никаких демонов, LaunchAgent и systemd-юнитов.

## Установка

macOS / Linux:

```bash
curl -fsSL https://github.com/chipato/chai/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/chipato/chai/releases/latest/download/install.ps1 | iex
```

Из исходников (нужен Rust):

```bash
git clone <repo> && cd chai
cargo build --release
./target/release/chai --version
```

## Использование

```bash
chai                      # проверка + прокси + agy
chai -- -p "привет"       # передать аргументы в agy
chai -- --model gemini-4-neon-low
chai doctor               # только проверки, ничего не меняет
chai doctor --json
chai revert               # откатить изменения по журналу
```

## Как это работает

```
chai
 ├─ preflight: agy, curl, конфиг, журнал
 ├─ выбор живого релея (TLS-проверка через curl --resolve)
 ├─ локальный CONNECT-прокси 127.0.0.1:<port>
 │    ├─ daily-cloudcode-pa.googleapis.com → релей
 │    ├─ aicode.googleapis.com             → релей
 │    ├─ generativelanguage.googleapis.com → релей
 │    └─ остальные хосты                  → напрямую
 ├─ env для agy: HTTP(S)_PROXY, ALL_PROXY, NO_PROXY, CLOUD_CODE_URL
 ├─ agy (тот же терминал)
 └─ выход → прокси остановлен
```

TLS не расшифровывается: клиент делает handshake с настоящим hostname, `chai`
выбирает только IP. Сертификаты не подменяются.

## Конфиг

`~/.config/chai/config.conf` (на Windows — `%USERPROFILE%\.config\chai\config.conf`):

```ini
relay = 45.131.64.204
hosts = daily-cloudcode-pa.googleapis.com, aicode.googleapis.com, generativelanguage.googleapis.com
cloud_code_url = https://daily-cloudcode-pa.googleapis.com
timeout = 12
```

Можно указать несколько релеев через запятую — выбирается самый быстрый живой.

## Безопасность и обратимость

- системные файлы не изменяются;
- `CLOUD_CODE_URL` в оболочке не перезаписывается (используется только для дочернего процесса, если не задан);
- журнал изменений — `~/.local/share/chai/journal.tsv`;
- `chai revert` восстанавливает всё по журналу;
- пароли и токены не читаются и не сохраняются.

## Политика версий

- Язык: **Rust, последний stable**, зафиксирован через `rust-toolchain.toml`;
- edition: **2024** (актуальный);
- внешние библиотеки: **нет вообще** — только стандартная библиотека, поэтому
  обновлять нечего и нечему устаревать;
- CI гоняет сборку и тесты на Ubuntu, macOS и Windows (`ci.yml`);
- релизы собираются под darwin arm64/x86_64, linux x86_64/arm64, windows x86_64.

## Лицензия

MIT.
