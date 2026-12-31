# Rust migration architecture

Updated 2026-12-31 (local). Production entry points use Rust. Compatibility evidence and remaining limits: [migration status](MIGRATION_STATUS.md).

## Scope and source of truth

The API, domain model, calculations, build, local launcher and browser UI are implemented in Rust. The browser executes the Rust application as WebAssembly. Keep `backend/` and `frontend/` runnable as references for differential tests and rollback until functional and data compatibility are confirmed.

The current executable contracts take precedence over dated status prose. In particular, `frontend/src/types/domain.ts` declares `CURRENT_SCHEMA_VERSION = 3` and `CURRENT_ENGINE_VERSION = "2.2.0-provisional"`. The headers of `docs/contracts/domain-and-engine.md` and some hierarchy comments still describe an earlier stage. Read those documents together with `docs/decisions/ADR-0006-process-hierarchy.md`, the current DTOs, and their regression tests. This migration does not add built-in factory templates, BOM, periodic material supply, or new financial assumptions. `GET /api/templates` remains an authenticated `{"items":[]}` response.

Reference map:

| Behavior | Reference files |
| --- | --- |
| Models, versions, editable migration | `frontend/src/types/{domain,documentVersion}.ts`, `frontend/src/data/defaultConfigs.ts` |
| Pure hierarchy | `frontend/src/hierarchy/{types,validation,projection,commands}.ts` |
| Calculations | `frontend/src/engine/`, its tests and fixture JSON |
| HTTP and persistence | `backend/app/{routers,schemas,services,repositories,models,core}/`, `backend/migrations/versions/` |
| Local durability, synchronization and identity | `frontend/src/storage/`, `frontend/src/store/{clientStores,useProjectStore,useAuthStore}.ts` |
| UI and navigation | `frontend/src/app/`, `frontend/src/features/`, `frontend/src/styles/`, `frontend/e2e/` |
| UX and visual baseline | `docs/design/{design-system,workspace-ux-revision,workspace-ui-revision,process-hierarchy-flows,process-hierarchy-ui,buffer-playback-flow}.md` |

## ADR-R1: one modular workspace

`rust/Cargo.toml` contains six packages. Arrows point to dependencies:

```text
pf-launcher ---> pf-server ---> pf-domain
                                   ^
pf-web --------> pf-engine --------+
   +-------------------------------+
pf-build (builds and packages the browser distribution)
```

| Package / path | Responsibility | Excluded dependencies |
| --- | --- | --- |
| `pf-domain` / `rust/crates/domain` | Document types, defaults, version checks, migration, hierarchy validation/projection/commands, result contracts | HTTP, SQL, browser, runtime clock, Yew |
| `pf-engine` / `rust/crates/engine` | Graph normalization, DES, buffer history, finance, metrics, optimizer, deterministic input hash | HTTP, SQL, browser, wall clock, random generation |
| `pf-server` / `rust/crates/server` | Axum routes, DTO validation, authorization, services, SQLx repositories, configuration, startup migrations | UI or browser state |
| `pf-web` / `rust/crates/web` | Yew CSR components, SVG editor, application state, browser transport, IndexedDB, navigation, PWA coordination | Server runtime or database client |
| `pf-build` / `rust/crates/build` | Compile and bind WASM, fingerprint assets, generate the offline manifest and package macOS | Node.js, npm, Python |
| `pf-launcher` / `rust/crates/launcher` | Local PostgreSQL lifecycle, restore into a fresh directory and serve the app | Node.js, Python, browser engines |

`pf-server` and `pf-web` share `pf-domain`. The browser runs `pf-engine` locally, including offline. The API stores immutable run snapshots and facts. `pf-launcher` links the server directly and manages a separate PostgreSQL 17 instance for local use.

`serde_json::Value` is appropriate for version preflight, deliberately invalid drafts, exact historical payloads, and bounded JSONB. Public accepted models and service DTOs have named Rust types. A `Value` adapter must never silently replace malformed fields with zero, an empty array, or false and then report a valid result.

## ADR-R2: dependencies and build boundary

The workspace manifest is the executable dependency declaration; `rust/Cargo.lock` records exact resolution. Initial declared baselines checked against primary crate documentation on this date are Axum 0.8.9, Tokio 1.55.1, SQLx 0.9.1, Yew 0.23.0 CSR, wasm-bindgen 0.2.131, and web-sys/js-sys 0.3.108. Serde 1.0.229 and serde_json 1.0.154 were already present locally. These are baseline choices, not claims that no newer release exists.

Use established Argon2, JWT, SHA-256 and HMAC implementations. Use `num-bigint` for engine exact decimal/rational arithmetic and SQLx `bigdecimal` for persisted facts. `rust_decimal` is insufficient for every existing `NUMERIC(38,18)` value. Browser APIs are accessed through wasm-bindgen/web-sys; Yew provides components and events. `pf-build` builds the web assets; generated JavaScript/WASM binding glue is expected and does not reintroduce application logic in TypeScript. A service worker and manifest remain web-platform assets.

The manifest specifies edition 2024 and Rust 1.94. The local builds used Rust 1.101.0; minimum compiler support is not independently verified.

Primary documentation locations: `https://docs.rs/axum/0.8.9`, `https://docs.rs/tokio/1.55.1`, `https://docs.rs/sqlx/0.9.1`, `https://docs.rs/yew/0.23.0`, `https://docs.rs/wasm-bindgen/0.2.131`, `https://docs.rs/web-sys/0.3.108`.

## Data and public Rust contracts

The Rust facade follows the implementation's chosen names:

```rust
// pf-domain
pub const CURRENT_SCHEMA_VERSION: u32 = 3;
pub const CURRENT_ENGINE_VERSION: &str = "2.2.0-provisional";
pub fn assert_supported_document_versions(raw: &serde_json::Value) -> Result<(), DocumentError>;
pub fn migrate_project_document(raw: &serde_json::Value) -> Result<DocumentMigrationResult, DocumentError>;
pub fn migrate_project_document_value(raw: &serde_json::Value) -> Result<DocumentValueMigrationResult, DocumentError>;
pub fn validate_hierarchy(sheet: &ProcessSheet) -> HierarchyValidationResult;

// pf-engine: model errors are returned as diagnostics in the analysis.
pub fn analyze_sheet(sheet: &ProcessSheet, calculated_at: &str) -> SheetAnalysisResult;
```

`DocumentMigrationResult` contains `document: ProjectDocument`, `migrated: bool`, and `warnings: Vec<ValidationDiagnostic>`; the value variant retains the original editable field values. Additional normalization/simulation/optimizer helpers remain internal to the crate until their source-equivalent signatures are implemented and tested; consumers can depend on `analyze_sheet` now. Malformed boundary JSON returns a structured decoding/validation error, not a fabricated valid `ProcessSheet`.

Wire constraints:

- Document and calculation fields keep exact camelCase names, Russian enum strings, units, and ID values. HTTP envelope fields keep snake_case. Optional omission is distinct from explicit `null`; use the existing `Optional<T>` representation or an equivalent three-state type where needed.
- Editable import permits root missing/1 with only missing/1 sheets, root 2 with only 2 sheets, or root 3 with only 3 sheets. Check every version before cloning/defaults/mutation. Missing differs from null. Reject zero, negatives, fractions, strings, future versions, mixed versions and pre-v3 `hierarchy`.
- Migrate missing/v1 through v2 to v3; v2 to v3 changes version labels only and does not synthesize hierarchy. V3 is a no-op. Preserve explicit invalid draft values for later diagnostics. HTTP write DTOs retain the narrower accepted v2/v3 shapes and reject unknown fields.
- New defaults produce a universal editable v3 project. Do not interpret unknown time or output as zero. Do not populate absent observations from simulation.
- Hierarchy is an optional view/organization sidecar with `containers`, `id`, `title`, `parentContainerId`, `memberEntityIds`. It does not become physical material flow. Validate unique IDs across all sheet objects, exclusive membership, allowed production members, parents, cycles, nonempty transitive contents, 1,000 containers, depth 32, 6,000 direct memberships, and the existing size bounds. Preserve absent hierarchy; explicit null/empty invalid hierarchy is not silently removed.
- Invalid hierarchy gives a flat read-only recovery view and original-document export. It does not invent a physical DAG error or erase valid physical results. Container commands preserve production IDs/arrays, require the exact dissolution confirmation set, and apply as one undo/durable operation. Focus/navigation remains presentation state.
- Historical run snapshots retain their stored schema/engine versions, hash, summary, and original input. Read v2/v3 without migrating or recomputing immutable snapshots. A new calculation creates a new run.

## Deterministic engine parity

The full `SheetAnalysisResult` is the compatibility boundary: diagnostics, normalized graph, station metrics, CP lower bound, DES output and lead times, manual/automatic marks, WIP, finance, bottleneck, personnel, BZP, takt status and calculation metadata. Preserve unavailable/null states, provisional labels and existing diagnostic codes.

1. Seconds are fractional `f64`; all external values are checked for finiteness/range. Staff never automatically divides cycle time. Parallel-independent resources and explicitly confirmed parallel-split cycles retain their distinct semantics. Ref nodes are navigation only.
2. Preserve finite initial source stock, explicit per-edge initial WIP, complete transport batches, FIFO queues, buffer blocking, AND assembly, deterministic fan-out policy, shared logistics, quality sequences, horizon inclusion, stalls and resource utilization from the reference DES. No invented material, random arrivals, or extrapolation beyond the horizon.
3. Event priority is time, event sequence, entity ID. IDs and canonical key ordering match JavaScript UTF-16 lexicographic comparison, including supplementary Unicode; Rust UTF-8 byte ordering alone differs. Limits are 100,000 components, 1,000,000 events and 200,000 buffer-history changes. A limit produces the corresponding diagnostic/status, not plausible partial aggregates.
4. Buffer history uses its own observation counter, `timelineVersion:1`, sparse changes and right-continuous slices. Limit-exceeded history still preserves final state and reports that history is unavailable. Keep original edge IDs through every hierarchy level and playback view.
5. Manual marks and automatic forecast remain separate. Preserve monotonicity/completeness validation and explicit unknown effective output. A manual-data error must not silently replace user observations with DES values.
6. Money uses exact decimal parsing of the JavaScript numeric representation, integer kopecks and half-up rounding. Validate safe-number limits before converting to public rubles. Avoid binary `value * 100` and unchecked integer arithmetic. Preserve normalized-period versus provisional RCK accounting, fastener exclusions and division-by-zero behavior.
7. Input hash uses the existing calculation projection and SHA-256. Include schema/engine versions; exclude hierarchy, positions, presentation labels, focus and caller timestamp. Preserve entity/set-array canonicalization and omission versus null. Exact canonical serialization must match JavaScript number formatting (`1.0`/`1`, negative zero, exponents) and UTF-16 ordering. Verify historical hashes in their explicit historical engine context.
8. No clock, random source, network, template-name branches or input mutation in either pure crate. The caller supplies `calculated_at`. Compare native and WASM results as well as TypeScript and Rust.

## HTTP/API compatibility

Keep the origin, `/api` prefix, method, status, authentication requirement, role matrix, pagination and error body. The primary schema is `backend/app/schemas/`; `frontend/src/api/{dto,responseDecoders,runDto}.ts` describes consumer expectations.

| Route | Methods / result |
| --- | --- |
| `/api/health/live` | GET 200, liveness without DB |
| `/api/health`, `/api/health/ready` | GET 200 with DB connected, or 503 canonical error |
| `/api/teams` | POST 201 team bootstrap + session |
| `/api/auth/join`, `/api/auth/login`, `/api/auth/refresh` | POST session; join 201, others 200 |
| `/api/auth/logout`, `/api/auth/me` | POST 204; GET current profile |
| `/api/teams/{team_id}/invites` | POST 201 / GET paginated |
| `/api/teams/{team_id}/invites/{invite_id}` | DELETE 204 |
| `/api/templates` | GET empty items (the editable example is bundled locally in `pf-web`) |
| `/api/projects` | POST 201 / GET paginated summaries |
| `/api/projects/{project_id}` | GET / PUT detail, DELETE 204 (optional `expected_version`, 409 on mismatch) |
| `/api/projects/{project_id}/runs` | POST 201 append-only snapshot / GET summaries |
| `/api/projects/{project_id}/runs/{run_id}` | GET complete immutable snapshot |
| `/api/projects/{project_id}/losses` | POST 201 / GET paginated |
| `/api/projects/{project_id}/losses/{loss_id}` | PUT independent OCC / DELETE 204 |
| `/api/projects/{project_id}/acceptance-check` | POST 201 persisted criteria for a stored run |
| `/api/projects/{project_id}/acceptance-checks` | GET paginated checks |
| `/api/openapi.json`, `/api/docs` | GET schema and browser docs under the API prefix |

All list envelopes are `{items,total,limit,offset}`; default limit 20, range 1–100, offset >=0. Keep route-specific `sort_by` allowlists, asc/desc validation, filters and stable tie ordering; no unvalidated SQL identifier interpolation. Errors are `{detail,code,field_errors:[{field,message,code}],meta}` in Russian. Project/loss `409 VERSION_CONFLICT` includes `meta.server_version` and `meta.server_updated_at`; no write occurs on conflict. A stored v3 project cannot be overwritten by v2 even with the current expected version (`422 UNSUPPORTED_SCHEMA_VERSION`).

Run payload scalar fields, `summary`, snapshot schema and version metadata must agree exactly as current create validators require. Preserve zero versus unavailable output, fractional quantities, decimal strings/numbers and monetary scales. A server may call the engine for new explicit functionality, but compatibility POST currently validates/persists client calculations; it must not silently reattribute old outputs to Rust. `Idempotency-Key` remains accepted by CORS and clients. Do not claim durable exactly-once semantics merely because that header exists; preserve current create recovery/OCC behavior and test uncertain responses.

## PostgreSQL and transactions

Retain the existing ten business tables: `teams`, `users`, `invites`, `refresh_tokens`, `projects`, `project_sheets`, `shift_runs`, `loss_cases`, `acceptance_checks`, `seed_history`. UUID identity, foreign-key actions, checks, indexes, timestamps and JSONB split follow `backend/app/models/tables.py` and Alembic revisions 0001/0002. Project hierarchy persists in `project_sheets.graph_jsonb` only when present.

`shift_runs.valid_output`, `nzp_qty`, `vpp_min` and `bottleneck_load_pct` retain `NUMERIC(38,18)`; money retains `NUMERIC(14,2)`; raw output stays integer. Preserve exact decimal values at the DB/JSON boundary using `BigDecimal`, including decimal acceptance deviations. Never pass all persisted facts through `f64`.

Project replacement locks and verifies the team-owned parent, expected version, sheet integrity and child references in one transaction; loss cards have their own versions. Run and acceptance creation lock the parent for lifecycle safety. Removing or renaming sheets/entities must not orphan losses and protected historical links. No global in-memory repository substitutes for PostgreSQL.

Fresh Rust SQL migrations must reproduce the old schema after revision 0002. An existing Alembic DB must not have its tables recreated by SQLx. Under advisory transaction lock 7130001: recognize `alembic_version = 0002`, validate the expected schema, and adopt it into a recorded SQLx baseline without running creation DDL; reject unknown/partial revisions. Apply future changes once using SQLx. Never run both migrators as independent concurrent schema owners. Test fresh creation, legacy adoption, concurrent startup, unsupported baseline rejection and rollback before runtime cutover. Alembic sources remain unchanged.

## Authentication and privacy boundary

Retain anonymous role accounts, team isolation and permission checks on every request. Permissions are source-equivalent: all roles read; leader/analyst/developer edit projects, runs and losses; leader deletes projects and manages invites; leader/analyst/checker create acceptance checks. Foreign-team resources return the same not-found behavior. Check the current DB user's active status/team/role, rather than trusting token claims alone.

Keep interoperable Argon2id PHC passwords (time 3, memory 65,536 KiB, parallelism 4, hash 32 bytes, salt 16 bytes), HS256 access tokens with existing claims/required validations, secure random invite/refresh values and hashed database token storage. Argon2 work belongs in bounded blocking work. Refresh rotates a family under the user lock; reused refresh tokens commit family revocation before returning 401. Preserve concurrent refresh/logout protection, expiry and rate limiting.

Refresh cookie defaults: `pf_refresh_token`, HttpOnly, SameSite=Lax, path `/api/auth`, configured Secure and expiry. Refresh and cookie logout retain `X-Requested-With` CSRF checks. Access tokens stay memory-only. Keep production secret/bootstrap checks, strict allowed CORS origins/methods/headers, safe generic errors, request IDs, no-store/nosniff/referrer headers, and document JSON guards (2,000,000 bytes, depth 40, explicit forbidden personal/secret fields and existing detected patterns). No passwords, tokens, invite codes, DB parameters or submitted documents in logs.

## Browser durability and UI parity

Preserve IndexedDB `process_factory_db`, version 1, stores `projects`, `outbox`, `draftRuns`, `templates`. Compound keys are `[ownerKey,id]`, except outbox `[ownerKey,key]`; each store has `by-owner`. Owner is exactly `guest` or `user:<teamId>:<userId>`. Offline identity stays in `process-factory-offline-identity`, version 1, `identity` store, key `current`, `{schemaVersion:1,profile}`; it grants no server authorization.

Project, pending operations, local revision and loss-generation sidecars commit atomically in one IDB transaction. A migration does not reset pending requests, uncertainty flags, expected server versions or revision counters. Run snapshots check the whole durable sheet and current owner/session generation, not just calculation hash: hierarchy can change without changing hash. Browser structured-clone values can contain invalid NaN/Infinity drafts; the migration bridge must preserve or explicitly reject them, never coerce them to null through JSON. Auth expiry, offline boot, account switching and late async completions must not leak/overwrite another owner's state.

Port the current user workflows and CSS/SVG semantics: guest/team entry, project CRUD/import/export, sheets and baseline comparison, DAG editor and VSM modes, catalogue/Inspector, undo/redo, clipboard/pan/zoom, hierarchy navigation and commands, validation/spotlight return context, Q0 playback, analysis/shift/NZP, finance/personnel/safety, optimizer, run history/acceptance, loss journal/8D/Ishikawa root selection, conflict resolution and settings/invites. Preserve hash routes, history state and browser back/forward behavior.

Use the approved light workspace in [DESIGN.md](../../DESIGN.md): a searchable project list, SVG editor with contextual inspector, and comparable tabular metrics. Native controls, focus return, keyboard/touch affordances, role restrictions, numeric intermediate drafts, dirty form guards, owner/sheet scoping, pending indicators and error announcements remain functional requirements. Check actual screenshots at 1440, 768, 390 and 320 CSS pixels plus 200% text/zoom where the existing tests prescribe it.

Keep one-origin PWA behavior, manifest/icon and offline shell. The worker precaches current hashed WASM/glue/CSS assets, never caches API responses or falls back to HTML for `/api`, updates only after draft/durability guards allow it, and retains explicit waiting/update behavior. Test reload offline, first visit limitations, stale workers, interrupted update, unsaved drafts and old IndexedDB records. Serving a static page without these behaviors is a pending PWA gate.

## Ownership and parity gates

The Rust launchers and Compose configuration are the default. [Rollback](rollback.md) and [browser handover](browser-rollback.md) describe the reference path. New releases require a fresh verification of the changed behavior.

This table records the scope of evidence, not an assertion of universal compatibility. See [the running report](MIGRATION_STATUS.md) for test conditions, counts and limitations.

| Gate | Required evidence | Evidence |
| --- | --- | --- |
| G0 baseline | Existing test suites/known failures recorded; fixture provenance and feature inventory fixed | Recorded; one known reference frontend failure |
| G1 domain | Legacy/v2/v3 corpus, absent/null/future/mixed versions, hierarchy commands/projection, loss roots and IDB-compatible JSON pass | Fixture and regression suites |
| G2 engine | All reference engine scenarios, seeded differential corpus, exact hashes/money/diagnostics/order and native/WASM output comparisons pass | Native and WASM comparisons |
| G3 API/DB/auth | Every listed endpoint, roles/team isolation, strict DTOs, decimal precision, OCC/lifecycle/race tests and existing DB adoption pass against PostgreSQL 17 | Reference API suite on PostgreSQL 17 and 18 |
| G4 editor/navigation | Real editor/VSM/hierarchy/undo/clipboard/history/spotlight flows pass desktop/mobile/keyboard with current screenshots | Chromium; selected widths and touch flows |
| G5 analysis/8D | Metrics/manual/NZP/finance/safety/personnel/optimizer/run/acceptance/loss/Ishikawa/conflict flows pass | Chromium and engine comparisons |
| G6 offline/PWA | Existing-owner DB read, atomic outbox, uncertain response recovery, expiry/account switch, offline reload and safe update pass in real browser | Chromium with previous storage and service worker |
| G7 release | Reproducible locked native/WASM builds, lints/tests, one-origin runtime smoke, independent code/security and visual/UX reviews, rollback exercised | Local macOS arm64 and Docker runtime/restore verified; Windows runtime still open |

Retain TypeScript and Python harnesses, reference runtimes and their fixtures until all relevant compatibility gates have passed. The production build and startup paths do not require these tools. Keep documented adjustments to obsolete labels and fixtures separate from application behavior.

## Risks and accepted debt

The largest risks are canonical JSON/hash differences, finance precision, historical snapshot mutation, IDB transaction lifetimes under async WASM, owner-generation races, container sidecar loss, subtle DES ordering, server migration adoption, and incomplete UI coverage. These are release gates, not reasons to reduce scope.

For existing installations, test on a copy first. Preserve the original database, the original application assets and the browser origin until the migration is accepted. Never run two versions as concurrent writers.
