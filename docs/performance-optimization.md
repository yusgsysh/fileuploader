# Performance and idle-memory optimizations

Each change below maps to a finding in `docs/performance-audit.md`. Numbers in
`docs/performance-benchmark.md` come from `.github/workflows/performance.yml`;
nothing was accepted on the strength of the diff alone.

## 1. Idle-aware progress loop

Files: `src/progress.rs`, `src/services/task_manager.rs`

The old `start_background` ran `ProgressRegistry::tick` on a 500 ms interval for
the life of the process. The loop now:

1. ticks immediately,
2. sleeps in `tokio::select!` (500 ms or a wake notification) while
   `ProgressRegistry::has_active()` is true,
3. otherwise awaits `ProgressRegistry::wait_for_work()`, which waits on a
   `Notify` fired by `ProgressRegistry::create`.

While a task is pending or running the SSE cadence is unchanged at 2 Hz. A newly
created task wakes the loop immediately, so it is never delayed by the idle
sleep. `Notify` retains one permit when no waiter is present, so a task created
between the `has_active` check and the await cannot be lost.

## 2. Stale-temp cleanup keeps its own hourly timer

Files: `src/services/task_manager.rs`

Cleanup previously ran after 7,200 progress ticks, which only meant one hour
because ticks were fixed at 500 ms. It now runs on a dedicated
`interval_at(now + 1h, 1h)` task. The first run is still one hour after boot and
the cadence does not depend on whether transfers are active.

## 3. Progress DTOs clone once instead of twice

Files: `src/progress.rs`

`dto_with_parts` used to clone the full `TaskRecord` and then `record_to_dto`
cloned most fields again. It now builds the DTO straight from the read guard.
`tick` also cloned the full record just to read `id`, `total_bytes` and
`temp_bytes` for the counter update; it now clones those three values only. The
serialized field set, field order and values are unchanged.

## 4. Bounded parts window without cloning the whole log

Files: `src/progress.rs`

`dto_with_parts` cloned every `PartInfo` and then dropped all but the newest 100.
`retained_parts` now clones the last 100 directly (or all of them when fewer than
100 exist) while `parts_completed` still reports the full length. This removes a
10,000-element clone per SSE tick for a 5 GiB upload with 5 MiB parts.

## 5. Allocation-free empty custom-header check

Files: `src/models/mod.rs`, `src/progress.rs`

`TaskRecord::has_custom_headers()` returns `false` for the empty and `{}` JSON
values without deserializing. `headers()` still parses the map where the values
are needed (HTTP preparation). This removes a JSON parse per active task per
tick and per task row in list responses for the common no-header case.

## 6. MEGA version is cached per executable

Files: `src/services/mega.rs`

`MegaService::status` ran `mega-version` and `mega-whoami` for every
`/api/system/status` request (the SPA polls it every 12 s). The version string is
now cached together with the executable path and its modification time. The
live part of the status, `mega-whoami` (server reachable, logged-in account), is
still executed on every request, so `server_running`, `logged_in` and `account`
stay fresh. Replacing the binary at the same path with an unchanged mtime keeps
the old diagnostic string until restart; documented in the benchmark notes.

## 7. Temp usage walk runs on the blocking pool

Files: `src/http/handlers/system.rs`

`/api/system/status` walked every task directory with `WalkDir` and `stat`
directly on a Tokio worker. The walk now runs in `spawn_blocking` with an owned
path, so a large MEGA temp tree cannot stall request handling on the async
workers. The response fields (`mega_temp_bytes`, `mega_temp_dirs`) are identical.

## 8. Startup does not wait for filesystem scans

Files: `src/services/task_manager.rs`

`startup` awaited `cleanup_stale_temp` before `booted` logged the server ready.
The interrupted-task update stays synchronous because it defines task state; the
stale-temp scan and the orphan multipart scan now run in background tasks that
skip live tasks exactly as before. Readiness is no longer proportional to the
number of leftover temp directories. On an empty data directory this is a
sub-millisecond change; it matters after a crash that left a large tree.

## 9. Container allocator policy: commit arenas on demand

Files: `Dockerfile`, `Containerfile`, `docker-compose.yml`

A fresh process probe measured 48.2 MiB idle RSS under the default policy:
24.4 MiB anonymous and 23.8 MiB file-backed (the release binary is ~36 MB on
disk). mimalloc v3's default `arena_eager_commit=2` eagerly commits 4 MiB arena
segments per thread on Linux overcommit hosts. Setting
`MIMALLOC_ARENA_EAGER_COMMIT=0` before the process starts measured 32.5 MiB
total / 8.1 MiB anonymous, and the full 15-minute idle run measured 31.5 MiB
instead of 47.6 MiB. `ALLOW_THP=0` and `PURGE_DELAY=0` variants were no better,
and `AnonHugePages` stayed 0, so the win is the eager arena commit rather than
huge pages.

The setting is in the container runtime environment because mimalloc reads it
before the application can export `.env`. The Performance workflow measured the
optimized deployment against the baseline deployment on the same runner:
idle RSS −33.7 %, peak RSS −34.2 %, recovery RSS −31.6 %, and throughput equal
or 0.6–2.9 % higher in every load scenario (within shared-runner noise). See
`docs/performance-benchmark.md`.

## 10. 300 MiB transfer memory budget

Files: `src/models/mod.rs`, `src/services/task_manager.rs`, `docker-compose.yml`,
`.env.example`, `docs/DEPLOYMENT.md`

The default part size is now 8 MiB instead of 16 MiB. Per task the pipeline holds
one assembler buffer, `max_pending_parts` channel slots and
`upload_concurrency` in-flight uploads, so the default transfer budget is

```text
8 MiB × (2 pending + 2 in-flight + 1 assembler) × (3 HTTP + 1 MEGA) = 160 MiB
```

plus the ~32 MiB idle process, HTTP chunks and TLS state. Compose now enforces
`mem_limit: 300m` and `memswap_limit: 300m`, and
`default_transfer_buffers_fit_the_300_mib_container` fails if a future default
or pipeline change breaks the 240 MiB buffer ceiling.

Part size is still a user setting; raising it or the concurrency raises memory
by the same formula. A file larger than `part_size × 9,950` (about 78 GiB with
the default) automatically uses a larger part so the S3 multipart upload stays
within its 10,000-part limit; this preserves the default 100 GiB file limit that
a fixed 8 MiB part would otherwise break.

The lower part size costs more S3 requests but keeps the same in-flight bytes at
concurrency 2; the measured `/healthz` benchmark is unaffected because it does
not exercise transfers.

## 11. CI coverage added for the changed paths

Files: `.github/workflows/ci.yml`, `.github/workflows/performance.yml`

- `cargo check --all-targets --locked` as an explicit compile check.
- `cargo test --doc --locked` for documentation examples.
- `cargo test --all-targets --locked` and the release build stay required.
- A separate Performance workflow builds the release binary on a pinned runner,
  measures cold/warm start, 15 minutes of idle RSS/CPU/context switches,
  four load levels and post-load recovery, and compares the result with
  `docs/benchmarks/baseline.json` using `scripts/compare_benchmark.py`.

## Rejected changes

See `docs/performance-audit.md` for the measurements/risk reasoning. The short
version:

- No change to the Tokio runtime: Laravel constructs it inside
  `Application::run`, and the workload is I/O bound.
- No change to the SQLite pool size or idle timeout without a measured recovery
  RSS problem.
- No bounded channel for progress writes: the public progress API is synchronous
  by design and the command rate is tiny.
- No allocator swap or periodic purge: only if the idle measurement shows a real
  retained-page problem.
- No frontend polling interval change: polling is request-driven and acts as the
  SSE fallback.
