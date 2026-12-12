# Performance benchmark

## Method

The benchmark is `.github/workflows/performance.yml` running
`scripts/benchmark.py` on a GitHub-hosted `ubuntu-24.04` runner. It builds the
release binary with `cargo build --release --locked` (no local Rust toolchain is
used) and then measures one process per run with a fresh SQLite database:

1. **Cold start** — empty data directory; time until `GET /healthz` returns 200.
2. **Warm start** — restart on the same database; same measurement.
3. **Idle 1 / 5 / 15 min** — no requests. `VmRSS`, CPU time from
   `/proc/<pid>/stat`, voluntary context switches and thread count.
4. **Load** — persistent HTTP/1.1 connections to `/healthz` (a real SQLite
   query), 2 s connection warm-up, then 10 s measured:
   light (1), normal (4), high (16), concurrent (32).
5. **Recovery** — RSS 30 s after the last request; peak RSS is `VmHWM`.

Environment: `RUST_LOG=warn`, MEGA auto-start disabled, no S3 configuration, no
frontend build needed for `/healthz`. `SERVER_PORT` is an ephemeral free port.
The same script, workflow and runner label are used for the baseline and the
optimized run, so the only intended difference is the application commit.

Output fields: `cold_start_ms`, `warm_start_ms`, `idle_rss_after_15m_kb`,
`idle.windows.*.{rss_kb,cpu_pct,voluntary_ctxt_switches,threads}`,
`load.<scenario>.{throughput_rps,p50_ms,p95_ms,p99_ms,error_rate,server_cpu_pct}`,
`peak_rss_kb`, `recovery_rss_kb`.

## Baseline and result

- Baseline: commit `40868f8` (the benchmark harness commit, application code
  unchanged from `fbd7774`), workflow run
  [49035869280](https://github.com/yusgsysh/fileuploader/actions/runs/49035869280).
- Optimized: commit `PENDING` (see the final report for the run id).

Baseline JSON is committed at `docs/benchmarks/baseline.json`. The optimized run
writes `benchmark.json` as a workflow artifact and the Performance workflow
compares it with `scripts/compare_benchmark.py`.

### Measurements

| Metric | Baseline | Optimized | Change |
|---|---:|---:|---:|
| Cold start | PENDING | PENDING | |
| Warm start | PENDING | PENDING | |
| Cold start RSS | PENDING | PENDING | |
| Warm start RSS | PENDING | PENDING | |
| Idle RSS (15 min) | PENDING | PENDING | |
| Idle CPU (15 min) | PENDING | PENDING | |
| Idle ctxt switches (1 min) | PENDING | PENDING | |
| Peak RSS (after load) | PENDING | PENDING | |
| Recovery RSS (30 s) | PENDING | PENDING | |
| Light load throughput | PENDING | PENDING | |
| Normal load throughput | PENDING | PENDING | |
| High load throughput | PENDING | PENDING | |
| Concurrent throughput | PENDING | PENDING | |
| Normal P50 / P95 / P99 | PENDING | PENDING | |
| High P50 / P95 / P99 | PENDING | PENDING | |
| Error rate | PENDING | PENDING | |

## Interpretation rules

- Only runs from `.github/workflows/performance.yml` are comparable. Local
  numbers, container numbers and shared-runner numbers have different CPU
  counts, cgroup limits and neighbours.
- GitHub's shared runners are noisy. A single run cannot prove a 2 % change.
  The comparison thresholds are intentionally loose (see
  `scripts/compare_benchmark.py`); a warning means "look", not "revert".
- RSS includes allocator-retained and page-cache pages. A lower RSS is not
  automatically a lower live heap; `recovery_rss_kb` is reported separately from
  `peak_rss_kb` for that reason.
- Idle CPU on a 100 Hz clock has 10 ms granularity; the context-switch count is
  the more sensitive signal for a timer that used to fire every 500 ms.
