# Performance and idle-memory audit

Scope: the Rust server in `src/`, its Tokio tasks, the SQLx store, the MEGA and
S3 adapters, and the few request loops the SPA runs. The audit was done by
reading the code and the framework sources in the Cargo registry before changing
anything. Measurements live in `docs/performance-benchmark.md`; only changes
that could be justified by those measurements were implemented.

Definitions used below:

- **Idle**: the process has finished startup and serves `/healthz`, but no
  browser tab, transfer, or admin request is active.
- **RSS**: `VmRSS` from `/proc/<pid>/status`, the resident set actually backed by
  physical pages. **Peak RSS** is `VmHWM`.
- **Retained memory**: allocator or cache pages kept after the work that used
  them finished. It shows up in RSS but is not live heap.

## How startup and idle are shaped

`src/main.rs` installs mimalloc and calls `app::configure().run()`. Laravel owns
the process: it creates a multi-thread Tokio runtime with
`tokio::runtime::Runtime::new()` (worker threads = CPU count), boots providers,
and serves HTTP. The application contributes these long-lived pieces:

| Piece | Where | Idle behaviour |
|---|---|---|
| SQLite pool | framework default: max 10, idle timeout 600 s | connections are opened lazily and reaped after 10 idle minutes |
| S3 client cache | `src/services/s3.rs:105` | one client per saved S3 configuration, invalidated on update/delete |
| progress registry | `src/progress.rs:180` | one entry per pending/running task, removed when the task is finished |
| progress ticker | `src/services/task_manager.rs:643` | 500 ms interval for the life of the process |
| daily cleanup tick | `src/app.rs:153` | sleeps 24 h between runs; no idle wakeups |
| MEGA status | `src/services/mega.rs:149` | executed per `/api/system/status` request, not in the background |

The runtime itself has no application-level configuration hook: `Application::run`
constructs it internally. Changing worker threads would mean bypassing the
framework entry point. The project is I/O bound, so the default is kept.

## Findings

### P0-1 — The progress ticker wakes up twice a second forever

- **Location**: `src/services/task_manager.rs:643` (`start_background`), called
  from `src/app.rs:148`.
- **Current implementation**: `tokio::time::interval(500 ms)` loops
  unconditionally. Every tick takes the registry read lock and iterates the
  state map, even when the map is empty.
- **Impact**: 172,800 timer wakeups per day with no work. Each wakeup is short,
  but it prevents the process from reaching a fully quiescent state, inflates
  voluntary context switches, and costs CPU on small containers. RSS is not
  reduced by this alone.
- **Trigger**: always, from boot.
- **Plan**: keep 2 Hz while a task is active (SSE contract), but block on a
  `Notify` when the registry has no active task. Wake the loop when a task is
  created. Keep the hourly stale-temp cleanup on its own timer so its cadence is
  unchanged.
- **Compatibility risk**: SSE updates while a task is active must stay at 2 Hz;
  a new task must be picked up immediately rather than up to 500 ms later.
- **Verification**: idle context-switch count and idle CPU from
  `scripts/benchmark.py`; existing task/SSE tests for the active path. The
  wake/notify sequence is checked by review plus those measurements.
- **Priority**: P0 (idle CPU).

### P0-2 — Periodic stale-temp cleanup is tied to the progress tick count

- **Location**: `src/services/task_manager.rs:652` (`ticks.is_multiple_of(7200)`).
- **Current implementation**: the cleanup runs after 7,200 progress ticks, i.e.
  about one hour only because ticks happen every 500 ms.
- **Impact**: coupling the two timers means an idle-aware ticker would silently
  disable cleanup. This is a correctness trap for P0-1.
- **Plan**: move cleanup to its own hourly `interval_at` task and keep the first
  run one hour after boot, matching the current cadence.
- **Compatibility risk**: none if the cadence is preserved.
- **Verification**: code review; the cadence is a named constant
  (`STALE_TEMP_INTERVAL`) and the idle benchmark shows the loop no longer wakes
  every 500 ms.
- **Priority**: P0 (required for P0-1).

### P1-1 — Progress DTOs duplicate the whole task record every tick

- **Location**: `src/progress.rs:530` (`dto_with_parts`), `src/progress.rs:684`
  (`record_to_dto`), caller `src/progress.rs:269` (`tick`).
- **Current implementation**: every tick clones the full `TaskRecord` (about 20
  `String`/`Option<String>` fields), then `record_to_dto` clones most of those
  fields again into the DTO. `tick` also clones the task record again to persist
  counters.
- **Impact**: two full record copies per active task per tick, i.e. ~4 copies per
  second per task, plus 100 `PartInfo` clones. With the default limit of four
  concurrent tasks this is small but constant allocation churn in the hot
  progress path.
- **Plan**: read the record once under its lock and build the DTO directly from
  the reference; clone only the two counter fields needed by the DB command.
- **Compatibility risk**: the serialized DTO must be byte-for-byte equivalent in
  field set and values. Field order is fixed by the struct and unchanged.
- **Verification**: existing API/SSE tests; `cargo clippy`; manual diff of the
  DTO construction.
- **Priority**: P1 (hot path, no schema change).

### P1-2 — Parts history is cloned in full and then truncated

- **Location**: `src/progress.rs:535`.
- **Current implementation**: `parts.clone()` clones every completed part (up to
  10,000 for a 5 GiB / 5 MiB multipart upload), then `drain(0..len - 100)`
  throws all but the last 100 away. `parts_completed` is taken before trimming,
  which is correct.
- **Impact**: one large allocation and N clones per tick during uploads, on top
  of serialization of the bounded payload.
- **Plan**: clone only the retained window (`skip(len - 100)`) while keeping
  `parts_completed = len`. Output is identical.
- **Compatibility risk**: none; the retained slice and counter are the same.
- **Verification**: unit test that the window is the last 100 parts and the
  counter stays the full length.
- **Priority**: P1 (large uploads).

### P1-3 — `has_custom_headers` re-parses JSON on every DTO

- **Location**: `src/progress.rs:721` calls `TaskRecord::headers()`;
  `src/models/mod.rs:593` parses `headers_json` with `serde_json`.
- **Current implementation**: every DTO built for SSE or list responses
  deserializes the header map just to ask whether it is empty.
- **Impact**: JSON parsing per active task per tick and per task row in list
  responses, even though almost every task has no custom headers.
- **Plan**: add `TaskRecord::has_custom_headers()` with an allocation-free fast
  path for `""`/`{}` and parse only when the JSON is non-empty. `headers()` is
  still used where the map itself is needed.
- **Compatibility risk**: none; the boolean result is unchanged.
- **Verification**: unit test for both empty and populated JSON.
- **Priority**: P1.

### P1-4 — Every MEGA status poll starts two processes

- **Location**: `src/services/mega.rs:149` (`status`), `:163` (`version`), `:166`
  (`whoami`); called by `src/http/handlers/system.rs:35` and the SPA every 12 s
  (`frontend/src/components/AppShell.tsx:30`).
- **Current implementation**: `status` runs `mega-version` and `mega-whoami` as
  separate child processes for every status request. `version` is static for a
  given binary but is never cached.
- **Impact**: process spawn plus fork/exec and MEGAcmd startup cost per poll, per
  open tab. This is the largest request-driven idle cost on a deployment with
  MEGAcmd installed.
- **Plan**: cache the `mega-version` result for the configured executable path
  (and its modification time); still run `whoami`, which is the actual live
  state. No change to the returned `MegaStatus` shape or freshness of
  `server_running`/`logged_in`.
- **Compatibility risk**: a binary replaced in place without changing its path
  and mtime keeps its old version string until restart. Documented; version is a
  diagnostic, not a control input.
- **Verification**: existing MEGA tests, `tests/contract.rs`; benchmark status
  polling (added as an optional script scenario is not needed; startup/idle
  measurements plus code review).
- **Priority**: P1 (CPU when a tab is open).

### P1-5 — Temp usage walks the filesystem on an async worker

- **Location**: `src/http/handlers/system.rs:36` calls `mega::temp_usage`
  (`src/services/mega.rs:1020`).
- **Current implementation**: recursive `WalkDir` + `stat` for every task
  directory runs directly inside the async handler. The same pattern exists in
  the MEGA download ticker (`src/services/mega.rs:420`) and startup cleanup
  (`src/services/task_manager.rs:1219`).
- **Impact**: blocks a Tokio worker while a large temp tree is walked; with
  several tabs polling, walks can queue ahead of requests. CPU cost is inherent
  to the feature, but it does not belong on the runtime workers.
- **Plan**: move the status-endpoint walk to `spawn_blocking` and move the
  startup stale-temp scan into the background cleanup task. Keep the download
  ticker sampling as is: it is active-task work and already samples every other
  tick; changing it would alter live byte progress timing.
- **Compatibility risk**: none; same data, same cadence, same endpoint shape.
- **Verification**: existing system status tests and benchmark load scenario.
- **Priority**: P1 (runtime responsiveness).

### P2-1 — Startup waits for the stale-temp scan before signalling readiness

- **Location**: `src/services/task_manager.rs:612` (`startup`), called from
  `src/app.rs:147` inside `booted`.
- **Current implementation**: `mark_interrupted_tasks` and a full
  `cleanup_stale_temp` scan are awaited before the server logs "ready". The
  orphan multipart cleanup is already spawned in the background.
- **Impact**: cold start scales with the number and size of temp directories
  (metadata only, but a large tree costs time). Adds to boot latency after a
  crash that left many directories.
- **Plan**: keep `mark_interrupted_tasks` synchronous (it determines task state)
  and move the temp scan into the existing background cleanup task. The scan is
  idempotent and skips active tasks by token and database status, so moving it
  cannot delete live work.
- **Compatibility risk**: stale directories are removed a moment later instead
  of before readiness; no API or data change.
- **Verification**: startup time in the benchmark on an empty tree will be
  unchanged; behaviour verified by the existing cleanup tests/review.
- **Priority**: P2 (startup).

### P2-2 — One database writer task and unbounded channel per progress entry

- **Location**: `src/progress.rs:75` (`spawn_db_writer`), `:198`.
- **Current implementation**: each `ProgressState` owns an unbounded mpsc
  channel and a spawned writer task. Pending tasks get a state as soon as they
  are created, so queued tasks each hold a sleeping task until they run.
- **Impact**: a few hundred bytes of task plus channel per queued task; commands
  are small and rate-limited (counters at 1 Hz per active task). The unbounded
  channel is intentional: `set_status`/`set_source` are synchronous and must not
  block a transfer on SQLite.
- **Decision**: keep. Bounding it would force async persistence through the
  public progress API, changing cancellation and error semantics. The queue is
  already capped by `max_queued_tasks + max_http_tasks + max_mega_tasks`.
- **Verification**: none needed; documented as an accepted trade-off.
- **Priority**: P2 (no measurable win expected).

### P2-3 — A new reqwest client per HTTP task

- **Location**: `src/services/http.rs:106`.
- **Current implementation**: each task builds its own `Client` with a private
  pool, then drops it at task end.
- **Impact**: TLS handshake and connection setup are per task, not per process;
  an idle process holds no client. Caching clients by settings fingerprint would
  save setup on the second task but risks serving stale timeout/proxy settings.
- **Decision**: keep. The measured load path is the HTTP server; no idle effect.
- **Priority**: P2.

### P2-4 — SQLite pool defaults from the framework

- **Location**: framework `ConnectionConfig` defaults: max 10 connections, idle
  timeout 600 s.
- **Current implementation**: SQLx opens connections lazily; the framework pool
  keeps them up to 10 idle minutes.
- **Impact**: after a burst, up to ten SQLite connections may hold page caches
  for ten minutes, which inflates post-load RSS but not idle-after-15-min RSS.
  Lowering the maximum risks write contention during uploads; the store writes
  counters at 1 Hz per task.
- **Decision**: keep, measure recovery RSS. If the measurement shows a large
  retained pool, revisit `DB_MAX_CONNECTIONS`.
- **Priority**: P2.

### P2-5 — S3 client cache is per configuration

- **Location**: `src/services/s3.rs:105`.
- **Current implementation**: `HashMap<config id, CachedClient>`, replaced when
  `updated_at` changes and explicitly invalidated on update/delete
  (`src/http/handlers/s3_configs.rs:61`,`:82`).
- **Impact**: bounded by the number of saved configurations; no idle growth.
- **Decision**: keep.
- **Priority**: P3.

### P2-6 — SPA polling while a tab is open

- **Location**: `frontend/src/components/AppShell.tsx:30` (status every 12 s),
  `frontend/src/pages/TasksPage.tsx:30` and
  `frontend/src/pages/TaskDetailPage.tsx:62` (tasks every 5 s).
- **Current implementation**: polling is a reconciliation layer on top of SSE.
- **Impact**: request-driven, not a background task. After P1-4/P1-5 the status
  poll is a cheap SQLite count plus one `whoami` process instead of two.
- **Decision**: keep the intervals to preserve freshness and SSE fallback
  behaviour. An open dashboard is not "idle" under the definition above.
- **Priority**: P3.

### P3-1 — Allocator retention

- **Location**: `src/main.rs:4` (mimalloc), `Dockerfile`/`Containerfile` runtime
  environment.
- **Impact**: mimalloc v3's default `arena_eager_commit=2` means an arena on a
  Linux overcommit host commits 4 MiB segments eagerly. On the benchmark runner
  the deployed baseline idled at 47.6 MiB RSS, split into 23.8 MiB anonymous
  (`RssAnon`) and 23.7 MiB file-backed (`RssFile`, mostly the 36 MB binary). A
  fresh process probe measured 48.2 MiB at startup under the default policy and
  32.5 MiB with `MIMALLOC_ARENA_EAGER_COMMIT=0`; after a light load the split was
  49.1 MiB vs 33.1 MiB. `MIMALLOC_ALLOW_THP=0` was similar and
  `MIMALLOC_PURGE_DELAY=0` weaker; `AnonHugePages` stayed 0, so eager arena
  commit, not huge pages, was the cause.
- **Plan**: adopt `MIMALLOC_ARENA_EAGER_COMMIT=0` in the container runtime
  environment (Dockerfile/Containerfile and Compose), where it is defined before
  the process starts. Verify load throughput with the same-workflow A/B run; if
  eager commit is needed for the transfer hot path, revert the setting and keep
  the smaller code-only changes.
- **Compatibility risk**: none at the API level. The trade-off is page faults
  while an arena grows; the Performance workflow's same-runner comparison is the
  gate.
- **Priority**: P1 once the measurement confirmed the size (promoted from P3).

### P3-2 — Allocator choice

- **Location**: `src/main.rs:4`.
- **Decision**: keep mimalloc. A system-allocator build was not evaluated
  because the probe showed the retention is a policy setting, not an inherent
  cost of the allocator; swapping it would trade a known throughput profile for
  an unmeasured one. The 25 MiB file-backed portion is the binary itself and is
  not allocator-controlled.
- **Priority**: P3.

### P3-3 — Tokio runtime configuration

- **Location**: framework `src/foundation/console.rs` (`Runtime::new()`).
- **Impact**: worker threads equal CPU count, blocking pool default 512 (threads
  are created on demand). Idle workers sleep in epoll. Changing the runtime
  would require bypassing `Application::run`, and the workload is I/O bound.
- **Decision**: keep and document. `spawn_blocking` calls added for filesystem
  scans use the existing blocking pool.
- **Priority**: P3.

### Follow-up — the transfer pipeline was sized for a 1 GiB container

- **Location**: `AppSettings::default` (`src/models/mod.rs`), pipeline channels in
  `src/services/task_manager.rs`, `docker-compose.yml`.
- **Finding**: an HTTP/MEGA task holds an assembler buffer of `part_size`, a
  pending channel of `max_pending_parts` parts and up to `upload_concurrency`
  in-flight parts. With the old 16 MiB default, 2+2 concurrency and four task
  slots, the worst case was ~320 MiB of transfer buffers before the ~32 MiB
  process, which does not fit a 256–300 MiB container.
- **Plan**: 16 MiB parts with a 1+1 pipeline and three task slots use 144 MiB.
  The task manager also reads the cgroup memory limit and clamps effective task
  slots and pipeline depth (a 64 MiB part becomes one transfer at a time in
  256 MiB). Compose enforces 256 MiB.
- **Compatibility risk**: stored settings are unchanged; only effective
  concurrency is clamped, and the reduction is logged. Part layout on S3 changes
  but object content and API do not.
- **Verification**: `default_budget_fits_the_256_mib_container`,
  `a_64_mib_part_serializes_transfers_in_a_256_mib_container`,
  `without_a_memory_limit_the_configured_concurrency_is_used` and
  `part_size_grows_to_keep_s3_parts_bounded`; CI.
- **Priority**: P1 (hard limit from the operator).

## Explicitly rejected "optimisations"

- Switching every `String` field to `Box<str>`/`Arc<str>`: touches the public
  DTO/DB row types, needs serialization and SQLx changes, and the benchmark must
  first show that DTO construction is a bottleneck.
- Replacing `HashMap` in the registry with a sharded map: at most a handful of
  concurrent tasks; the lock is uncontended.
- Lowering `max_connections`, `broadcast` capacity, or SSE to 1 Hz: risks
  correctness (SQLite writer contention, lagged subscribers, stale UI) for no
  measured idle gain.
- Aggressive `malloc_trim`/periodic allocator purging: would add CPU wakeups.
  `MIMALLOC_PURGE_DELAY=0` was measured in the probe and reduced RSS by less
  than 1 MiB, so it is not adopted.

## Verification plan

1. `scripts/benchmark.py` on GitHub Actions: cold/warm start, 15-minute idle
   sampling, light/normal/high/concurrent load, recovery RSS. Same workflow and
   runner label for baseline and follow-up.
2. `cargo fmt`, `cargo clippy --all-targets`, all tests (unit, integration,
   contract, doc) and release build in CI; no local Rust toolchain is used.
3. Regression comparison against `docs/benchmarks/baseline.json` with
   `scripts/compare_benchmark.py`.
