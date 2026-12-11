# Homebrew

[English](../homebrew.md) · Русский

Пользователи macOS могут ставить chipai из tap проекта:

```sh
brew trust XopoIII/chipai
brew install XopoIII/chipai/chipai
brew upgrade chipai
```

Homebrew 7 не загружает формулы из стороннего tap, пока ему не доверят; `brew
trust` — однократное подтверждение, и `brew install` тоже может спросить.

Формула ставит готовый архив под текущую архитектуру и проверяет sha256 из
`checksums.txt` релиза. Шага сборки и зависимостей нет.

## Обновления

Homebrew владеет копией в своём cellar, поэтому `chipai update` отказывается её
заменять и отправляет к `brew upgrade chipai`. Фоновая служба держит свою копию в
`/usr/local/bin/chipai`; после `brew upgrade` один раз запустите `chipai install
--yes`, чтобы служба подхватила новый бинарник.

## Публикация релиза

`scripts/update-tap.sh [tag]` скачивает `checksums.txt`, переписывает
`Formula/chipai.rb` в `XopoIII/homebrew-chipai` и пушит его. Без тега берётся
последний релиз. Запускайте после каждого тега; иначе tap устаревает.

## Нотаризация

Архивы macOS подписаны ad-hoc, без нотаризации. Нотаризация требует Apple
Developer ID и платного членства, которого у проекта нет; без неё macOS может
попросить подтверждение при первом запуске скачанного бинарника. Homebrew
скачивает через `curl`, поэтому атрибут quarantine обычно отсутствует и
запроса не появляется. Если Gatekeeper всё же блокирует бинарник:

```sh
xattr -d com.apple.quarantine "$(brew --prefix)/bin/chipai"
```

или разрешите его один раз в System Settings → Privacy & Security.
