# Инструменты

[English](../tooling.md) · Русский

Строгие настройки для языков, которые проект использует или может добавить.
Принцип: инструменты всегда актуальны, дерево — с нулём замечаний, и каждое
подавление имеет причину.

## Rust

- Последний stable, закреплён через `rust-toolchain.toml` (`channel = "stable"`).
- Edition 2024.
- Ноль внешних крейтов по умолчанию; новая зависимость должна удалять больше
  кода, чем добавляет, и проходить `cargo deny`.
- Линты живут в `Cargo.toml` (`[lints.rust]`, `[lints.clippy]`): clippy
  `all = deny`, `pedantic = warn`, плюс restriction-линты для `unwrap`, `expect`,
  `panic`, `dbg!`, `todo`, `unimplemented`, `float_cmp`, `get_unwrap`.
- `rustfmt.toml`: edition 2024, `max_width = 100`, LF.
- `clippy.toml`: пороги сложности, `BTreeMap` вместо `HashMap` для
  детерминированного вывода, без `std::env::set_var` и `remove_var`.
- `deny.toml`: advisories, лицензии, источники; неизвестные registry и git-источники
  отклоняются.
- `cargo machete` — для неиспользуемых зависимостей.
- Файлы ограничены 500 строками (`scripts/check-file-size.sh`).
- Пробелы, которые закрывает CI:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
cargo machete
```

## Приёмочный прогон

`scripts/lab-matrix.sh` пишет один отчёт на машину: версия, `chai status --json`,
`chai doctor --json`, живой `chai check --json`, список релеев и браузерный dry run.
Запускайте его перед релизом на Windows, macOS и Linux минимум из двух сетей
провайдеров и сравнивайте отчёты. Прогон хорош, когда в статусе есть строка
`model` с возрастом, у доктора нет проваленных строк, а живая проверка говорит
`"ok":true`.

Прогон намеренно не перенесён в CI: ему нужна настоящая сеть, авторизованный
`agy` и отдельная машина на каждую ОС. В CI остаётся плановый job `network.yml`
для той части, что запускается где угодно: он спрашивает публичных провайдеров,
сохраняет отчёт доктора артефактом и никогда не валит pull request.

## Проверки upstream

`tests/upstream-versions.json` закрепляет официальные Linux x64 архивы App и CLI с их
версиями и контрольными суммами. `tests/verify_upstream_versions.py` сравнивает закреплённые
версии со страницей загрузки Google, сервисом манифестов CLI и реестрами расширений VS Code;
плановый workflow `upstream.yml` открывает или обновляет issue при расхождении.
`tests/verify_upstream_artifacts.py` скачивает закреплённые архивы, проверяет их хеши и
запускает игнорируемые `official_*` тесты Rust на одноразовых копиях:

```sh
python3 tests/verify_upstream_versions.py --self-test
python3 tests/verify_upstream_artifacts.py --current-only
```

Fixture-тесты никогда не запускают скачанные бинарники App или CLI.

## Go (если добавится Go-инструмент)

- **Последний релиз Go, сейчас 1.27.4.** Директива `go` в `go.mod` соответствует
  ему.
- Форматирование и импорты: `gofumpt` и `goimports`, группировка через `gci`.
- Статический анализ: `staticcheck`, `go vet` с `shadow`, `govulncheck`.
- Линтинг: `golangci-lint` v2 со строгой базой:

```yaml
version: "2"
run:
  timeout: 5m
linters:
  default: none
  enable:
    - errcheck
    - govet
    - ineffassign
    - staticcheck
    - unused
    - bodyclose
    - copyloopvar
    - errorlint
    - exhaustive
    - gci
    - gofumpt
    - gosec
    - misspell
    - musttag
    - nilerr
    - noctx
    - prealloc
    - revive
    - rowserrcheck
    - sqlclosecheck
    - usestdlibvars
    - wastedassign
  settings:
    govet:
      enable-all: true
      disable:
        - fieldalignment
    revive:
      rules:
        - name: exported
        - name: package-comments
  exclusions:
    generated: strict
formatters:
  enable:
    - gofumpt
    - gci
```

- Команды:

```sh
gofumpt -w .
go vet ./...
staticcheck ./...
govulncheck ./...
go test -race -shuffle=on -cover ./...
golangci-lint run
```

- Инструменты объявляются директивой `tool` в `go.mod` (Go 1.24+), чтобы версии
  путешествовали вместе с модулем.
