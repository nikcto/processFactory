# G0: исходный React, 30 декабря 2026

Проверка типов и production-сборка прошли. В Vitest воспроизводится одна ошибка исходного интерфейса/теста. В первом полном прогоне была ещё одна нестабильная ошибка. Исходный `frontend/` не изменялся: `diff -qr frontend/src rust/target/frontend-baseline/src` вернул 0, SHA-256 обеих копий `package-lock.json` — `692cf792beff62270434c340da0a550ba24080ecedd7865200d1fae40405d7b9`.

Команды из корня проекта на macOS для новой копии (Node v24.24.0 из Codex, npm 11.11.1):

```sh
mkdir -p rust/target
cp -R frontend rust/target/frontend-baseline
cd rust/target/frontend-baseline
node_bin="$HOME/.cache/codex-runtimes/codex-primary-runtime/dependencies/node/bin"
run_npm() { env PATH="$node_bin:$PATH" "$node_bin/node" /opt/homebrew/bin/npm "$@"; }
run_npm ci --prefer-offline --no-audit --no-fund --fetch-retries=1 --fetch-retry-mintimeout=1000 --logs-dir=./npm-logs
run_npm run typecheck
run_npm run build
run_npm test
run_npm test -- src/app/hierarchyRecovery.test.tsx src/app/offlineWorkspace.test.tsx
run_npm test -- --maxWorkers=3
```

Первая попытка `run_npm ci --offline --no-audit --no-fund` завершилась `ENOTCACHED` для `fake-indexeddb@6.2.8`. С `--prefer-offline` в песочнице получен `ENOTFOUND registry.npmjs.org`, после предоставления сетевого доступа та же команда установила 431 пакет без подмены версий.

| Проверка | Результат |
| --- | --- |
| typecheck | Код 0: приложение, движок и E2E TypeScript |
| build | Код 0: Vite 8.4.0, 101 модуль, PWA precache 13 записей, `rust/target/frontend-baseline/dist/` для проверки отката |
| Vitest 5.1.2, полный набор | Код 1: 1458/1460 тестов, 98/100 файлов прошли |
| Повтор двух файлов | Код 1: 9/10 тестов, 1/2 файлов прошли |
| Полный набор с тремя воркерами | Код 1: 1459/1460 тестов, 99/100 файлов прошли |

- Во всех прогонах [offlineWorkspace.test.tsx:53](../../frontend/src/app/offlineWorkspace.test.tsx#L53) не находит кнопку «Офлайн · локальная копия». [App.tsx:378](../../frontend/src/App.tsx#L378) выводит кнопку синхронизации при конфликте версий. [ProjectsScreen.tsx:158](../../frontend/src/features/projects/ProjectsScreen.tsx#L158) показывает текст офлайн-режима как статус. Последующие проверки локального редактирования и запрета приёмки в этом тесте не выполнялись.
- Только в первом прогоне [hierarchyRecovery.test.tsx:49](../../frontend/src/app/hierarchyRecovery.test.tsx#L49) не нашёл кнопку «Запустить прогон приёмки». Оба повтора прошли без изменения теста. Причина нестабильности не установлена.

Это результаты исходного React. Браузерные сценарии и проверка отката в эти числа не входят.
