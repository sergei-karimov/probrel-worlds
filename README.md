# Probrel Worlds Studio — комплект для агентской разработки

Этот комплект предназначен для размещения в корне будущего репозитория `probrel-worlds`. Он задаёт единый процесс работы человека и coding-агентов, начиная с M0 Walking Skeleton и заканчивая критериями выпуска v0.1.

## Состав

| Файл | Назначение |
|---|---|
| `AGENTS.md` | Обязательные правила для любого агента в репозитории |
| `docs/PRODUCT_TECHNICAL_SPEC_V0_1.md` | Основной источник продуктовых и технических требований |
| `docs/ARCHITECTURE.md` | Границы модулей, потоки данных и контракты |
| `docs/DEVELOPMENT_RULES.md` | Правила Rust, TypeScript, API, хранения, ошибок и зависимостей |
| `docs/ACCEPTANCE_CRITERIA.md` | Критерии приёмки M0–M5 и всей v0.1 |
| `docs/TESTING_STRATEGY.md` | Unit, integration, e2e, replay, oracle и ручная проверка |
| `docs/UNIT_TEST_GUIDE.md` | Практический стандарт написания unit-тестов |
| `docs/AGENT_WORKFLOW.md` | Постановка задач, коммиты, проверка и отчётность агента |
| `docs/M0_IMPLEMENTATION_PLAN.md` | Конкретный объём и последовательность первой реализации |
| `CODEX_M0_PROMPT.md` | Готовый первый промпт для Codex |

## Как начать

1. Скопируйте содержимое комплекта в корень репозитория.
2. Поместите актуальную спецификацию в `docs/PRODUCT_TECHNICAL_SPEC_V0_1.md`, если появится более новая версия.
3. Убедитесь, что Codex имеет доступ к репозиторию Probrel и его исходникам.
4. Передайте Codex содержимое `CODEX_M0_PROMPT.md` целиком.
5. После завершения проверьте не только отчёт агента, но и доказательства из `docs/ACCEPTANCE_CRITERIA.md`.

## Главное правило

M0 должен быть маленьким, но настоящим. Лучше один параметр, одна модель и простой график, полученные реальным Probrel-runtime, чем законченный интерфейс с заранее записанными результатами.

## После M0

Не переходите автоматически к полировке UI. Сначала примите M0 по документу приёмки, затем реализуйте M1 Worlds kernel: неизменяемые миры, общий шум, бюджеты, канонические хеши, отмена и строгий replay. Только после этого строится флагманский GridFork end-to-end.

---

## M0 Walking Skeleton — как запустить

Состояние: реализован M0 (см. `docs/M0_IMPLEMENTATION_PLAN.md`). Один технический пакет `packs/m0-cyberfork` (статус модели `synthetic`) выполняется настоящим Probrel через библиотечный адаптер.

### Требования

- Rust 1.97.1 (фиксируется `rust-toolchain.toml`, та же версия, что у Probrel);
- Node.js 20+ и npm;
- сеть при первой сборке: Cargo загружает Probrel из `https://github.com/sergei-karimov/Probrel.git` по точному commit `909710c841fd6ab39d74e1ee925ab89c706cd8c0`.

### Команды (из корня репозитория)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix apps/studio ci
npm --prefix apps/studio run lint
npm --prefix apps/studio run typecheck
npm --prefix apps/studio run test -- --run
npm --prefix apps/studio run build
cargo run -p worlds-http -- serve --workspace ./worlds-workspace
```

Последняя команда запускает бинарник `worlds` на `http://127.0.0.1:7878/`: API под `/api/v0.1`, собранная Studio из `apps/studio/dist`. Параметры: `--packs <dir>` (по умолчанию `packs`), `--studio <dir>` (по умолчанию `apps/studio/dist`), `--port`, `--host` (только loopback без флага `--allow-non-loopback`). Результаты пишутся в `<workspace>/runs/<runId>/`.

Для разработки UI: `npm --prefix apps/studio run dev` (Vite на `127.0.0.1:5173`, проксирует `/api` на `127.0.0.1:7878`).

### Ручной сценарий

1. Запустить сервер, открыть `http://127.0.0.1:7878/`.
2. В блоке Pack виден пакет и статус «Synthetic model — not calibrated to data».
3. Ввести Protection score `1.5` — ошибка под полем, Run недоступна. Ввести `0.2`, N = `50`, нажать Run.
4. Блок Run показывает статус и счётчики из SSE; по завершении — гистограмма Annual loss, знаменатель, таблица событий выбранного `sampleIndex`.
5. Перезагрузить страницу: run открывается из сохранённых файлов (`#run=<runId>` и список Saved runs). Кнопка «Show manifest.json» показывает манифест.

### Устройство

| Crate / каталог | Ответственность |
|---|---|
| `crates/worlds-core` | Чистые типы и проверки: pack/world/experiment/request, `set`-вмешательства, RFC 8785 + BLAKE3, seed policy, проверки ABI, записи JSONL, статусы, манифест. Без IO и без Probrel |
| `crates/worlds-probrel-adapter` | Единственный crate с типами Probrel: компиляция, проверка сигнатуры entrypoint по типизированному HIR, JSON → значения Probrel, одна траектория на машине Probrel, декодирование `SimulationResult` |
| `crates/worlds-store` | Загрузка пакетов и хешей, неизменяемые каталоги run, атомарная запись, проверка целостности при чтении |
| `crates/worlds-runner` | Подготовка run, последовательные N траекторий, счётчики, события прогресса, проверка пакета (compile + smoke) |
| `crates/worlds-http` | Бинарник `worlds`, тонкие axum-handlers, SSE, раздача Studio |
| `apps/studio` | Strict TypeScript + Vite без UI-фреймворка, SVG-гистограмма |
| `packs/m0-cyberfork` | M0 Pack; допущения — в его `README.md` |

**Интеграция с Probrel.** Адаптер вызывает `probrel_syntax::parse` → `probrel_types::check` → `probrel_core::lower`, проверяет entrypoint по типам HIR и выполняет `Machine::start_model` + `probrel_machine::run`, отвечая на каждый `Step::Sample` выборкой `Dist::sample` из ChaCha20 с seed от политики Worlds. Вложенный `infer` делегируется `probrel_infer::infer`. `observe`/`factor` в траекториях ABI `0.1-m0` отклоняются (`W0302`). Вывод `print` модели отбрасывается; stdout не используется.

**Worlds ABI `0.1-m0`.**

```text
model <entrypoint>(input: <InputRecord>, context: { sample_index: Int, horizon_ticks: Int })
    -> { metrics: List<(String, Float)>, events: List<(Int, String, String, Float)> }
```

Отличие от ABI `0.1` спецификации: нет аргумента `NoiseBundle` (в M0 он пуст), поэтому версия отдельная.

**Seed policy `worlds-m0-seed-v1`.** `seed = BLAKE3.derive_key("probrel-worlds worlds-m0-seed-v1 endogenous", JCS(["worlds-m0-seed-v1", "endogenous", namespace, sampleIndex, resolvedHash, modelComputeHash]))`, 32 байта используются как seed ChaCha20. `namespace` берётся из `noise.namespace` эксперимента. Время, `runId` и порядок выполнения в seed не входят.

### API M0

| Метод | Путь | Примечание |
|---|---|---|
| GET | `/api/v0.1/health` | |
| GET | `/api/v0.1/packs` | `packs` и `unavailable` (пакеты, не прошедшие проверку) |
| GET | `/api/v0.1/packs/{packId}` | параметры, метрики, события, `defaultExperiment.revisionHash` |
| POST | `/api/v0.1/runs` | 202 + `runId`; повтор `requestId` с тем же телом → 200 и тот же run |
| GET | `/api/v0.1/runs` | список сохранённых run (дополнение M0 для Studio) |
| GET | `/api/v0.1/runs/{runId}` | статус, счётчики, `integrity` |
| GET | `/api/v0.1/runs/{runId}/stream` | SSE: `run_started`, `trajectory_completed`, `trajectory_failed`, `run_completed`, `run_failed`, `heartbeat`; `id` = `sequence`, поддерживается `Last-Event-ID` |
| GET | `/api/v0.1/runs/{runId}/metrics?offset=&limit=` | записи и знаменатель |
| GET | `/api/v0.1/runs/{runId}/events?sampleIndex=k` | события траектории или её ошибка |
| GET | `/api/v0.1/runs/{runId}/manifest` | |

Тело `POST /runs` (неизвестные поля отклоняются):

```json
{
  "requestId": "любая строка [A-Za-z0-9_-]{1,64}",
  "experimentId": "m0-cyberfork-default",
  "experimentRevisionHash": "blake3:… из GET /packs/m0-cyberfork",
  "trajectoryCount": 50,
  "interventions": [{ "op": "set", "path": "/company/protection_score", "value": 0.2 }]
}
```

`trajectoryCount` необязателен (по умолчанию `execution.trajectories` эксперимента, 200), допустимо `1..maxTrajectories` (5000). Ошибки: `{"error": {"code", "message", "path"?, "details"?}}`. Доменные коды `W0001`, `W0002`, `W0100`–`W0102`, `W0200`, `W0300`–`W0302`, `W0400`; транспортные `API_BAD_REQUEST`, `API_NOT_FOUND`, `API_PAYLOAD_TOO_LARGE` (тело > 64 KiB), `API_REQUEST_CONFLICT` (тот же `requestId` с другим телом), `API_RUN_NOT_FINISHED`, `API_RUNNER_STOPPED`.

### Ограничения M0 (не выдаются за возможности v0.1)

- Один мир и один default experiment; вмешательство `set` применяется к копии базового входа только для этого run, Fork World не создаётся.
- Общего шума нет: `noise.mode = "empty"`. Изменение параметра меняет `resolvedHash` и потому весь поток случайности — сравнивать два run попарно нельзя.
- Повторяемость `metricsHash`/`eventsHash` проверена локально (одна машина, macOS arm64); это не строгий replay v0.1 и не кроссплатформенное утверждение.
- Последовательный runner на одном рабочем потоке; отмены, кэша, SQLite, экспорта, session token нет.
- При превышении `maxEventsPerTrajectory` траектория неуспешна (`W0300`), но префикс событий не сохраняется (`diagnosticOnly` не реализован).
- SSE-лог хранится в памяти процесса; после перезапуска сервера поток сохранённого run отдаёт одно терминальное событие из манифеста.
- Run, прерванный остановкой сервера, остаётся с нетерминальным статусом и показывается как повреждённый (`integrity.ok = false`, `W0400`); автоматического восстановления нет.
- Автоматического браузерного e2e нет; браузерный сценарий проверялся вручную.
