# Локальная поставка для macOS

Из корня проекта выполните `scripts/package-macos.sh` на целевом Mac.
Скрипт вызывает из `rust/` команду `cargo run --locked -p pf-build -- --package-macos`.
Она проверяет архитектуру готового `rust/target/release/pf-launcher` и
упаковывает его с готовым `rust/dist`. Перед выпуском обновите оба компонента
из одной версии исходников: сам скрипт их не собирает. Результат:
`rust/target/package-check/ProcessFactory-macos-<архитектура>.zip`.
Если задан `CARGO_TARGET_DIR`, он заменяет `rust/target` и для launcher, и для ZIP.
Это локальный ZIP без нотариального заверения Apple. Для упаковки нужны
Rust с Cargo и системные zip, unzip и lipo. Для запуска Rust не нужен.

Временную копию интерфейса pf-build формирует из готовых `pkg/pf_web.js`,
`pkg/pf_web_bg.wasm` и текущих шаблонов и ресурсов, включая вложенные
шрифты WOFF2 и лицензии. Общий код сборки вычисляет список precache и SHA-256
в `sw.js`. Состав и содержимое файлов должны совпадать с `dist`. Лишние файлы
(включая скрытые), ссылки и подозрительные расширения вызывают ошибку.
Проверка не устанавливает, из какой версии Rust-кода собраны JS, WASM и launcher.
При расхождении пересоберите интерфейс. ZIP проверяется перед заменой
прежнего архива. После ошибки не публикуйте оставшийся старый ZIP.

Для финальной проверки из корня проекта:

~~~sh
archive="rust/target/package-check/ProcessFactory-macos-$(uname -m).zip"
check=$(mktemp -d "${TMPDIR:-/tmp}/Process Factory.XXXXXXXX")
unzip -q "$archive" -d "$check"
diff -qr rust/dist "$check/ProcessFactory/dist"
cmp rust/target/release/pf-launcher "$check/ProcessFactory/pf-launcher"
unzip -Z1 "$archive"
~~~

Обе команды сравнения должны завершиться без различий. В списке проверьте
шрифты и лицензии. Кроме dist в папке ProcessFactory должны быть только
pf-launcher, start.command и stop.command.

## Запуск

Распакуйте ZIP в доступную для записи папку. Нужны внешние бинарники
PostgreSQL 17 (`pg_ctl`, `initdb` и `postgres`); запускать службу не требуется.
Если они доступны в PATH, откройте `start.command`, затем в браузере
http://127.0.0.1:3001/. Для выхода нажмите Ctrl+C в окне запуска или
откройте `stop.command`. Если PATH в Finder не содержит PostgreSQL,
используйте Terminal. Пример из папки ProcessFactory:

~~~sh
export PF_PG_BIN="/opt/homebrew/opt/postgresql@17/bin"
export PF_RUST_PORT=3001 PF_RUST_PG_PORT=55441
./start.command
~~~

Для переноса команды из прежней установки сначала прочитайте
[инструкцию восстановления](restore-local.md). При заданном новом `PF_RUST_DATA`
можно выполнить `./start.command --restore "/путь/к/архиву.dump"`. После успешного
импорта запустите `./start.command` с теми же переменными. Дальнейшие запуски
не требуют архива. Для гостевых проектов используйте экспорт и импорт JSON.

Для остановки из другого окна в той же папке:

~~~sh
export PF_PG_BIN="/opt/homebrew/opt/postgresql@17/bin"
./stop.command
~~~

Подставьте путь к своей установке. У каждой копии по умолчанию свой
каталог `.runtime` внутри распакованной папки с БД, журналом и ключами.
Для одновременной работы копий выберите разные пары свободных портов.
Если задан `PF_RUST_DATA`, укажите один и тот же абсолютный путь при старте
и остановке конкретной копии. При обновлении сначала остановите приложение
и сохраните резервную копию данных и ключей. Не удаляйте и не пересылайте
папку `.runtime` вместе с приложением: для передачи используйте исходный ZIP.
