# Одноразовый перенос локальной базы в Rust

Команда `pf-launcher --restore <архив>` принимает **полный доверенный** архив
одной базы ProcessFactory (Alembic 0002, схема public, формат pg_dump -Fc).
Восстановление выполняет SQL из архива. Храните дамп и ключи в закрытой папке.
Потребуются готовый launcher, dist и PostgreSQL 17 с pg_restore, initdb,
postgres и pg_ctl. Работайте от обычного пользователя. Не переносите pgdata
между системами и не указывайте каталог старой установки в PF_RUST_DATA.

Если готового бинарника нет, сначала установите [инструменты сборки](deployment.md)
и выполните в каталоге `rust` по очереди, проверяя код выхода каждой команды:

~~~sh
cargo run --locked -p pf-build -- --release
cargo build --locked --release -p pf-launcher
~~~

Вернитесь в корень проекта. До импорта не запускайте обычный старт с выбранным
PF_RUST_DATA: он создаст пустую базу, и восстановление в этот путь будет запрещено.

## Снимок старой версии

Сохраните открытые проекты на сервере, отдельно экспортируйте локальные
черновики. Прекратите запись и закройте все клиенты до конца проверки.
Запишите количества проектов и прогонов, имена команд и значения нескольких
исторических прогонов. Оставьте старый PostgreSQL запущенным до конца pg_dump.
Если запись нельзя исключить, остановите старые API и фоновые задачи, сохранив
доступ к базе. Используйте pg_dump 17 для источника версии не выше 17.
Не передавайте пароль в аргументах: введите его в запросе pg_dump.

### Windows, PowerShell из корня проекта

В прежней установке адрес, пользователь и база заданы в DATABASE_URL из
.runtime/local-env.json. Не публикуйте строку подключения. Пример использует
порт старого локального launcher 55441, учитывает postgres-root.txt и читает
только имя роли и базы из URL. При другой конфигурации сверьте параметры.
Проверьте перед выполнением, что путь из postgres-root.txt — ваша junction
именно к .runtime этого проекта. Для обычного старта из CMD launcher проверяет
это соответствие и использует путь через junction для .runtime/rust-local,
оставляя .runtime/pgdata прежней установке. Явный PF_RUST_DATA имеет приоритет.
Для дампа и новой базы замените C:\PFPrivate на свою существующую закрытую
папку с правом записи и путём без кириллицы, включая родительские каталоги.

~~~powershell
$ErrorActionPreference = 'Stop'
$old = (Resolve-Path .runtime).Path
if (Test-Path .runtime/postgres-root.txt) { $old = (Get-Content .runtime/postgres-root.txt -Raw -Encoding UTF8).Trim() }
$source = [uri]((Get-Content .runtime/local-env.json -Raw | ConvertFrom-Json).DATABASE_URL)
if ($source.Host -notin @('localhost','127.0.0.1') -or $source.Port -ne 55441) { throw 'Check source address' }
$role = [uri]::UnescapeDataString($source.UserInfo.Split(':')[0])
$db = [uri]::UnescapeDataString($source.AbsolutePath.TrimStart('/'))
$privateDir = 'C:\PFPrivate'
$dump = Join-Path $privateDir ('factory-' + [guid]::NewGuid() + '.dump')
& "$old/pgsql/bin/pg_dump.exe" -Fc -W -h 127.0.0.1 -p 55441 -U $role -d $db -f $dump
if ($LASTEXITCODE) { throw 'Backup failed' }
./stop-reference-local.cmd
if ($LASTEXITCODE) { throw 'Check old services' }
~~~

В отдельной старой поставке используйте её исходный stop-local.cmd.
Для новой копии укажите путь к инструментам версии 17 и **несуществующий**
абсолютный каталог с существующим родителем. Не создавайте его заранее.

~~~powershell
$env:PF_PG_BIN = "$old/pgsql/bin"
$env:PF_RUST_DATA = Join-Path $privateDir 'Process Factory Rust 1'
$env:PF_RUST_PG_PORT = '55442'
$env:PF_RUST_PORT = '3000'
$env:PF_WEB_DIR = (Resolve-Path rust/dist).Path
Remove-Item Env:DEMO_SEED_PASSWORD -ErrorAction SilentlyContinue
$launcher = (Resolve-Path rust/target/release/pf-launcher.exe).Path
& $launcher --restore $dump
if ($LASTEXITCODE) { throw 'Restore failed; do not start' }
& $launcher
~~~

### macOS, Terminal

Если архив уже перенесён с Windows, пропустите pg_dump и задайте dump путём
к полученному файлу. Иначе подставьте действующие порт, роль и базу старого
PostgreSQL (для Docker проверьте опубликованный порт). Пример:

~~~sh
umask 077
export PF_PG_BIN="/opt/homebrew/opt/postgresql@17/bin"
dump="$(mktemp -d "$HOME/factory.XXXXXXXX")/factory.dump"
"$PF_PG_BIN/pg_dump" -Fc -W -h 127.0.0.1 -p 5432 -U process_factory -d process_factory -f "$dump"
~~~

Только при коде 0 остановите старую версию её штатной командой. Из папки
распакованного ZIP выполните (для исходников из корня проекта замените
./pf-launcher на ./rust/target/release/pf-launcher и dist на rust/dist):

~~~sh
export PF_PG_BIN="/opt/homebrew/opt/postgresql@17/bin"
export PF_RUST_DATA="$HOME/Process Factory Rust 1"
export PF_RUST_PG_PORT=55442 PF_RUST_PORT=3000 PF_WEB_DIR="$PWD/dist"
unset DEMO_SEED_PASSWORD
./pf-launcher --restore "$dump" && ./pf-launcher
~~~

Вместо прямого вызова для импорта можно передать те же аргументы
`--restore <архив>` через start-local.cmd, start-local.sh или start.command
в ZIP с готовым бинарником. Выполняйте импорт только один раз.

## Проверка и возврат

Launcher запускает отдельный PostgreSQL на 127.0.0.1, восстанавливает в базу
postgres от pf_local одной транзакцией без прежних владельцев, ACL и привязки
к табличным пространствам. Нужны все секции TABLE DATA, включая пустые таблицы.
Проверяются версия и структура приложения. Роли PostgreSQL не переносятся;
если политики или объекты явно требуют дополнительных ролей, нужен отдельно
подготовленный совместимый архив от администратора. Не выдавайте pf_local
права суперпользователя. Пользователи самого приложения остаются в базе.

Успех — код 0 и сообщение Restore verified после остановки временного кластера.
Чтобы отменить импорт, нажмите Ctrl+C один раз и дождитесь выхода launcher.
Инициализация и запуск PostgreSQL могут сначала закончиться. Launcher дожидается
завершения pg_restore и останавливает свой временный кластер. При отмене до
публикации код выхода ненулевой, для новой попытки нужен другой путь.
Не закрывайте принудительно окно терминала во время остановки.

При ошибке не удаляйте restore.pending и не запускайте приложение с новой
пустой папкой. Проверьте журнал restore.pending/postgres.log. После прерывания
проверьте pg_ctl -D "<новый каталог>/restore.pending/pgdata" status и только
для своего работающего временного кластера выполните с тем же -D команду
pg_ctl -m fast -w stop. Для повторной попытки задайте новый путь и повторите
импорт. Предыдущая установка и исходный архив не меняются.

Для дальнейших запусков сохраняйте те же переменные и запускайте без аргументов.
Откройте **http://localhost:3000/** в прежнем профиле браузера, если именно
этот адрес использовался раньше. 127.0.0.1 и другой порт означают другой origin.
Дамп не включает хранилище браузера. Не очищайте его до экспорта черновиков.
Войдите заново: ключи сессий новые. Сверьте записанные значения и проекты,
проверьте повторный старт до возобновления записи.

Для отката остановите Rust через Ctrl+C или тот же бинарник с --stop и теми же
переменными. Дождитесь остановки. Запустите прежнюю поставку (на Windows
start-reference-local.cmd) с её исходными настройками и БД. Изменения после
переключения автоматически назад не копируются: сохраните их отдельно.
