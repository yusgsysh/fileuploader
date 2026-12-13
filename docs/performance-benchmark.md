# Performance benchmark

## Method

`.github/workflows/performance.yml` measures two release binaries **on the same
GitHub-hosted `ubuntu-24.04` runner, back to back**:

- **Baseline deployment**: the commit recorded in
  `docs/benchmarks/baseline.json` (currently `40868f8`, whose application code
  is `fbd7774`), built from that commit in a separate job and run with the
  default allocator environment.
- **Optimized deployment**: the current commit, run with the runtime
  configuration the containers use (`MIMALLOC_ARENA_EAGER_COMMIT=0`).

Both are built with `cargo build --release --locked` on GitHub Actions; no local
Rust toolchain is used. `scripts/benchmark.py` then measures each binary with a
fresh SQLite database:

1. **Cold start** — empty data directory; time until `GET /healthz` returns 200.
2. **Warm start** — restart on the same database.
3. **Idle 1 / 5 / 15 min** — no requests. `VmRSS`, `RssAnon`, `RssFile`,
   `AnonHugePages`, CPU time from `/proc/<pid>/stat`, voluntary context
   switches, thread count.
4. **Load** — persistent HTTP/1.1 connections to `/healthz` (a real SQLite
   query), 1–2 s connection warm-up, then 10 s measured: light (1), normal (4),
   high (16), concurrent (32).
5. **Recovery** — RSS 30 s after the last request; peak RSS is `VmHWM`.
6. **Allocator probe** (optimized binary only) — fresh process per variant,
   3 s startup settle, 2 s light load, 10 s idle. This is not part of the
   before/after comparison; it attributes the idle RSS.

Environment: `RUST_LOG=warn`, MEGA auto-start disabled, no S3 configuration,
`SERVER_PORT` is an ephemeral free port. The same script, workflow and runner
label are used for both binaries, and both runs in the result below ran on runner
`GitHub Actions 1000001175`, so runner generation and neighbour noise affect
both measurements equally.

The baseline artifact records VmRSS in KiB. An earlier standalone run (workflow
`49035869280`) multiplied the already-KiB `/proc` values by
`SC_PAGE_SIZE/1024`; `docs/benchmarks/baseline.json` divides every RSS field of
that artifact by 4 and carries an `rss_correction` note. No non-RSS value was
changed. The results below come from the fixed script.

## Results

- Workflow: [Performance run 49042087677](https://github.com/yusgsysh/fileuploader/actions/runs/49042087677)
- Code commit: `4fb23bc`
- Baseline commit: `40868f8`
- Runner: `GitHub Actions 1000001175` (4 vCPU, Linux `7.0.0-1020-azure`)
- Kernel THP mode: `always [madvise] never`

### Memory and idle

| Metric | Baseline | Optimized | Change |
|---|---:|---:|---:|
| Cold start RSS | 46.9 MiB | 30.9 MiB | −34.0 % |
| Warm start RSS | 47.0 MiB | 30.9 MiB | −34.3 % |
| Idle RSS (1 min) | 47.6 MiB | 31.5 MiB | −33.7 % |
| Idle RSS (5 min) | 47.6 MiB | 31.5 MiB | −33.7 % |
| Idle RSS (15 min) | 47.6 MiB | 31.5 MiB | −33.7 % |
| Idle anonymous (15 min) | 23.8 MiB | 7.9 MiB | −66.8 % |
| Idle file-backed (15 min) | 23.7 MiB | 23.6 MiB | −0.6 % |
| Peak RSS (after load) | 50.6 MiB | 33.3 MiB | −34.2 % |
| Recovery RSS (30 s) | 48.7 MiB | 33.3 MiB | −31.6 % |
| Idle CPU (15 min) | 0.21 s / 0.0233 % | 0.09 s / 0.0100 % | −57.1 % |
| Idle ctxt switches (1 min) | 0 | 0 | no signal |

RSS values are `VmRSS`/`VmHWM` in KiB / 1024. The idle values are stable from
the first minute to minute fifteen; there is no growth trend. The idle
context-switch counter did not observe the timer work on this kernel (it reads
0 for both), so idle CPU time is the signal used for the progress-loop change.
The ~23.6 MiB file-backed floor is the release binary itself (36 MB on disk);
the allocator change removes anonymous retention, not executable pages.

### Startup and load

| Metric | Baseline | Optimized | Change |
|---|---:|---:|---:|
| Cold start | 22.4 ms | 22.4 ms | 0 % |
| Warm start | 21.6 ms | 21.3 ms | −1.4 % |
| Light throughput | 5835.9 req/s | 5868.4 req/s | +0.6 % |
| Normal throughput | 5739.2 req/s | 5809.3 req/s | +1.2 % |
| High throughput | 6337.2 req/s | 6523.4 req/s | +2.9 % |
| Concurrent throughput | 6389.7 req/s | 6506.4 req/s | +1.8 % |
| Normal P50 / P95 / P99 | 0.549 / 1.537 / 2.500 ms | 0.542 / 1.529 / 2.478 ms | equal |
| High P50 / P95 / P99 | 1.807 / 7.081 / 10.620 ms | 1.745 / 6.942 / 10.541 ms | equal |
| Concurrent P50 / P95 / P99 | 3.689 / 14.293 / 21.467 ms | 3.566 / 14.218 / 21.564 ms | equal |
| Error rate (all scenarios) | 0 % | 0 % | unchanged |

The small throughput differences are within shared-runner noise; nothing
regressed. Both binaries answer `/healthz` (a SQLite `SELECT 1`) in the same
load harness, so the comparison is like for like.

### Allocator probe (optimized binary, fresh process)

Idle after the 2 s light load:

| Variant | Idle RSS | Anonymous | File-backed |
|---|---:|---:|---:|
| default | 49.1 MiB | 25.9 MiB | 23.3 MiB |
| `MIMALLOC_ARENA_EAGER_COMMIT=0` (adopted) | 33.1 MiB | 9.4 MiB | 23.8 MiB |
| `MIMALLOC_ALLOW_THP=0` | 32.5 MiB | 8.8 MiB | 23.7 MiB |
| `MIMALLOC_PURGE_DELAY=0` | 47.7 MiB | 24.0 MiB | 23.7 MiB |
| all three (`low_retention`) | 32.1 MiB | 8.4 MiB | 23.7 MiB |

`MIMALLOC_PAGE_COMMIT_ON_DEMAND=1` had no effect. `AnonHugePages` stayed 0, so
this is not a huge-page accounting artifact: mimalloc's eager 4 MiB arena
commit is the anonymous retention. Disabling THP alone is slightly smaller but
changes process-wide THP state with no additional benefit; the adopted
`MIMALLOC_ARENA_EAGER_COMMIT=0` is the narrowest setting that captures the win
and did not cost throughput in the load table above.

## Interpretation rules

- Only runs from `.github/workflows/performance.yml` are comparable. Local
  numbers, container numbers and different runner instances have different CPU
  counts, cgroup limits and neighbours. The same-runner A/B removes most of it,
  but a single run still cannot prove a 2 % change. The comparison thresholds in
  `scripts/compare_benchmark.py` are intentionally loose; a warning means
  "look", not "revert".
- RSS includes allocator-retained and file-backed pages. A lower RSS is not
  automatically a lower live heap; `RssAnon` and `RssFile` are reported
  separately, and recovery RSS is reported apart from peak RSS.
- Idle CPU on a 100 Hz clock has 10 ms granularity; 0.09 s over 900 s is
  hundreds of 500 ms timer runs avoided by the idle-aware progress loop, not a
  rounding error.
