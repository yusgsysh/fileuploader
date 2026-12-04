# Engineering Audit

Date: 2026-12-04
Scope: the Rust service, the React SPA, the SQLite layer, and the operational
scripts in this repository.

This document answers the five requests in the brief honestly. It records what
was measured, what was changed, and what is deliberately **not** claimed.

## Executive summary

| Request | Verdict |
| --- | --- |
| Make it 100× faster | Not possible end-to-end. Wall-clock time is the source download plus the bucket upload; both are external I/O. The measurable CPU-side hot spots were fixed, including one that is ~90× faster in a 10,000-part micro-benchmark. |
| Delete half the code, keep every feature | Not possible as stated. The code is already a thin service. A 40–50% cut is only possible by removing a feature family (MEGA, legacy import, or the SPA). Concrete options are listed below. |
| Find every edge case and logic hole | 20 issues were recorded and 15 were fixed in this pass. The remaining five are recorded with severity and reproduction notes. |
| Re-examine the technical approach | The architecture is sound for a self-hosted transfer appliance. The two structural weaknesses are the per-task in-memory progress state and the lack of a durable job queue. Both are addressed or scoped below. |
| Polish to a top-engineer standard | Formatting, clippy, tests, and release build are clean. The remaining polish items are operational (metrics, encrypted secrets at rest, migration policy). |

Baseline and current gates:

```
cargo fmt --all --check          clean
cargo clippy --all-targets -D warnings   clean
cargo test --all-targets         30 passed (7 suites)
cargo build --release --locked   clean
```

## 1. Performance

### Why 100× is the wrong target

For a task, the time is approximately:

```
T = bytes / source_bandwidth + bytes / bucket_bandwidth + overhead
```

`source_bandwidth` and `bucket_bandwidth` are outside this process. No amount of
Rust optimisation changes them. On a 1 Gbit/s link a 10 GiB transfer takes
~86 s; the application's CPU work is a few hundred milliseconds. The correct
goal is **not to add overhead** and **not to leak work while idle**.

### Fixed hot spots

1. **Per-part re-sort (the real 100× win).** `ProgressHandle::part_completed`
   used `Vec::sort_by_key` on every completed part. With 10,000 parts that is
   O(n² log n) comparisons. It now appends in the common in-order case and uses
   a binary-search insert otherwise: O(1) amortised, O(log n) search + O(n)
   memmove for rare out-of-order parts. In a release micro-benchmark with 10,000 parts this is ~90–95×
   faster (29 ms → 0.3 ms) and removes the quadratic term for maximum-size
   multipart uploads.
   (`src/progress.rs:515`, `src/progress.rs:674`)

2. **Terminal progress states never went away.** Every created task registered
   an `Arc<ProgressState>` and spawned its own DB-writer Tokio task. Completed
   tasks were only removed on delete/retry, so a long-running instance
   accumulated one state, one task, and one unbounded channel per task ever
   created. `finish_task` now removes the state after the final status is
   durably written; list/detail requests fall back to the SQLite row.
   (`src/services/task_manager.rs:747`, `src/progress.rs:235`)

3. **Runner slots leaked on early return.** `run_task` had early `return`s
   (task deleted, DB error, already terminal) that skipped `remove_runner`, and
   a panic skipped it too. The spawn wrapper now catches unwinds and always
   releases the slot, keyed by `run_id` so a retry is not removed by the old
   run. (`src/services/task_manager.rs:586`)

4. **Double lock in DTO assembly.** `dto_with_parts` cloned the parts vector and
   then locked it a second time for `parts_completed`, which could disagree with
   the payload. It now reads once. (`src/progress.rs:530`)

### Remaining performance work (not changed)

| Item | Impact | Recommendation |
| --- | --- | --- |
| MEGA `dir_size` walk every 500 ms | O(files) `stat` calls per tick; a 10k-file share costs ~20k syscalls/s | Rescan at 2 s, or use the percentage from `mega-get` for the bar and only rescan for temp bytes at 5 s. |
| One SQLite write per active task per second | WAL contention; fine at the configured 3+1 tasks, poor at 32+16 | Batch counter updates per tick in a single transaction. |
| One reqwest `Client` per HTTP task | New TLS session and pool per task; no connection reuse between tasks | Cache a client per settings version in `TaskManager`. |
| Double DNS lookup per request/redirect | `validate_host` resolves, then `SafeDnsResolver` resolves again at connect | Keep the resolver as the security boundary; make the pre-check optional/off the hot path. |
| Full `TaskDto` broadcast at 2 Hz per active task | ~10 KB × 66 events/s at maximum concurrency | Send deltas or a compact summary event; the UI already re-fetches on `resync`. |
| `std::fs` calls inside async paths | Temporary blocking of a worker | Move directory scans/deletes to `spawn_blocking`. |

## 2. Slimming

The repository is 13.8k lines. The Rust service is ~8k, the SPA ~5k. It is not
bloated in the usual sense; the size is feature surface.

### Safe reductions (no feature loss)

| Candidate | Lines saved (approx.) | Risk |
| --- | --- | --- |
| Merge `CreateTaskInput` and `CreateTaskRequest` (`src/http/handlers/tasks.rs:11`, `src/models/mod.rs:467`) | 60 | low |
| Collapse the two `mega-transfers` listing implementations (done in this pass) | 55 | none |
| Share S3 endpoint normalisation between `build_config` and `normalize_endpoint` | 30 | low |
| Replace the `status_code` table in `app.rs` with `AppError::code()` | 15 | low |
| Replace the hand-written IPv4/IPv6 block tables with an `ipnet` range table | 40 | medium (security-critical) |
| Delete committed `storage/app/testing_*.sqlite` and the duplicated `frontend/dist` build output | 0 Rust, less repo noise | none |
| Add `target/` to `.gitignore` (already there) and remove the 12 GB build directory from backups | 0 | none |

### Where a real 50% cut would come from

Only by removing a feature family:

- **Drop MEGA** (`src/services/mega.rs`, 1.1k lines plus UI and settings): ~25%.
- **Drop the legacy PBKDF2/import path** (`legacy_auth.rs`, `import_legacy.rs`, migrations): ~8%.
- **Drop the React SPA and serve a server-rendered form**: ~35%, but it is a
  product regression, not an engineering win.
- **Drop S3 multipart in favour of single `PutObject`**: ~700 lines, but it
  breaks large files and the core value proposition.

The brief says "keep all functionality", so none of these were done.

## 3. Confirmed defects and fixes

Severity: **H** = data loss / security / cross-tenant, **M** = wrong behaviour,
**L** = cosmetic or operational.

| # | Sev | Defect | Fix |
| --- | --- | --- | --- |
| 1 | H | Cancelling one MEGA task could cancel **every** MEGA transfer under the temp root. `cancel_server_transfers` fell back to `cancel_orphan_downloads(temp_root)` when the tag listing did not match, and matching used `destination.contains(root)` (so `task-1` matched `task-10`). | Refactored into `transfer_tags` + `cancel_transfer_tags`; matching is now path-component based (`destination_in_root`); the dangerous fallback was removed. (`src/services/mega.rs:562`, `src/services/mega.rs:1058`) |
| 2 | H | SSRF: 6to4 (`2002::/16`) and Teredo (`2001:0::/32`) literals passed the public-IP check while embedding `127.0.0.1`, RFC1918, or `169.254.169.254`. | Both tunnel forms are decoded and re-checked; ORCHID/benchmark prefixes are blocked. (`src/security.rs:122`) |
| 3 | M | Progress state and the per-task DB writer leaked for every completed task. | Terminal state is removed after the final durable write; early runner exits and panics release the slot. (`src/services/task_manager.rs:586`, `:747`) |
| 4 | M | `run_task` treated a legacy task with `resolved_source = NULL` as HTTP, so an imported MEGA task downloaded the HTML page instead of the share. | Falls back to `source_type`, and `run_mega` re-validates the share URL. (`src/services/task_manager.rs:636`) |
| 5 | M | Two simultaneous `POST /api/auth/setup` requests: the loser got a 500 from the unique constraint instead of 409. | On insert failure, re-count and return 409 if an account now exists. (`src/http/handlers/auth.rs:69`) |
| 6 | L | `part_completed` re-sorted on every part. | Binary insert. (`src/progress.rs:515`) |
| 7 | L | `dto_with_parts` read the parts lock twice. | Single read. (`src/progress.rs:530`) |
| 8 | L | `GET /healthz` returned the raw SQLx error text to unauthenticated callers. | Logs the error; returns `{"status":"error","detail":"database unavailable"}`. (`src/http/handlers/system.rs:91`) |
| 9 | L | `POST /api/system/mega/test` silently accepted malformed JSON as an empty test. | A non-empty malformed body now returns 400; an empty body still means "run the default checks". (`src/http/handlers/system.rs:68`) |
| 10 | M | `import_legacy` used `INSERT ... SELECT *`, which breaks when either schema gains a column and mis-maps when order differs. | `copy_table` intersects `pragma_table_info` for both schemas and copies only shared columns by name. (`src/console/import_legacy.rs:111`) |
| 11 | M | `retry_task` bypassed the queue limit, so a client could enqueue many retries at once. | Uses the same `count_nonterminal` hard limit as `create_task`. (`src/services/task_manager.rs:422`) |
| 12 | M | `cleanup_orphan_multipart` scanned only the newest 1,000 tasks, leaving older orphaned uploads forever. | Added `list_tasks_with_pending_upload` plus a partial index on `s3_upload_id`. (`src/db.rs:622`, `src/services/task_manager.rs:1199`) |
| 13 | M | `update_password` verified the current password without rate limiting; a stolen session could brute-force it. | Same per-minute limiter pattern as login, keyed by user id. (`src/http/handlers/auth.rs:152`) |
| 14 | L | `mega_whoami_path` was not validated, unlike the other MEGA executables. | `AppSettings::validate` rejects an empty path. (`src/models/mod.rs:334`) |
| 15 | L | No `Strict-Transport-Security` header. | Emitted when the request is HTTPS directly or through `X-Forwarded-Proto: https`. (`src/http/middleware/security_headers.rs:10`) |

## 4. Confirmed but not fixed

These need a product decision, a schema migration, or a larger refactor.

| # | Sev | Issue | Why it was left |
| --- | --- | --- | --- |
| 16 | H | S3 secret keys, source cookies, Basic-auth passwords, and task header values are stored **plaintext** in SQLite. | Encrypting them requires a key-rotation design and a migration; `APP_KEY` already exists. Recommended next step: AES-GCM envelope with `APP_KEY`, keep a `key_version` column. |
| 17 | M | `import_legacy` copies settings with `INSERT OR IGNORE`. The destination row `id=1` already exists because settings are seeded at first boot, so legacy settings are **never** imported. | The command is documented as "existing rows are left untouched"; changing it needs an explicit `--overwrite-settings` flag. |
| 18 | M | Schema changes are handled by `CREATE TABLE IF NOT EXISTS`, which does not add columns to an existing `tasks` table. A future release that adds a column will fail at `SELECT`. | Adopt forward-only SQL migrations for the store-owned tables, or add idempotent `ALTER TABLE` guards. |
| 19 | L | `cleanup_stale_temp` and the MEGA temp scan call blocking filesystem APIs on the async runtime. | `spawn_blocking`; the MEGA per-tick walk was already halved in this pass. |
| 20 | L | `frontend::index` reads `index.html` from disk on every SPA navigation. | Cache the file with an mtime check. |

## 5. Architecture review (unlimited-time view)

The current shape is correct for the problem:

```
HTTP/API -> TaskManager -> { HttpDownloader | MegaService } -> S3 multipart
                    \-> ProgressRegistry -> SSE + SQLite
```

Three changes would matter if the project were rebuilt from scratch:

1. **Durable queue instead of `tokio::spawn` per task.** Today the queue is the
   `pending` rows plus in-memory gates. A crash loses the in-flight position and
   marks tasks failed. A `jobs` table with `(task_id, state, lease_until)` and a
   single dispatcher would make restart recovery real, not a manual retry. It
   also removes the `tokens` map and the `DynamicGate` race surface.
2. **One storage abstraction for HTTP and MEGA.** Both pipelines produce a
   `Stream<Item = Bytes>`; MEGA currently writes to disk and re-reads. Feeding
   `mega-get` output through a FIFO/pipe (or using its `--path` streaming
   output) would remove the disk double-write and the temp-quota logic. The
   official tool does not expose a stable stream, so this is a research item.
3. **A single progress writer.** Replace one Tokio task + unbounded channel per
   task with one bounded writer that batches counter updates in a transaction.
   That caps memory, removes the per-task task, and makes SQLite contention
   predictable.

What should **not** change: the narrow SQLx store, the streaming part
assembler, the per-hop redirect validation, and the S3 multipart engine. These
are the parts that are hard to get right and they are already right.

## 6. Verification

```
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

New tests in this pass:

- `progress::tests::parts_stay_sorted_and_deduplicated`
- `mega::tests::matches_only_transfers_inside_the_task_directory`
- `security::tests::blocks_private_and_metadata_ips` (extended with 6to4/Teredo)
- `console::import_legacy::tests::copies_only_columns_present_in_both_schemas`

The S3 integration test remains opt-in via `TEST_S3_*` and exercises a real
multipart create/upload/complete/head/delete cycle.
