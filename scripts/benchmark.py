#!/usr/bin/env python3
"""Reproducible startup / idle / load benchmark for the fileuploader server.

The script only uses the Python standard library and the already built
`target/release/fileuploader` binary. It does not build anything.

Scenarios (all against the same process and data directory):

* cold start   - first start, empty database, time until `/healthz` answers
* warm start   - restart on the same database
* idle 1/5/15m - RSS, CPU and context switches while no request is sent
* light/normal/high/concurrent load - throughput and latency percentiles
* recovery     - RSS 30 seconds after the last request

Output is a JSON document compatible with `scripts/compare_benchmark.py`.
"""

from __future__ import annotations

import argparse
import http.client
import json
import os
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

CLK_TCK = os.sysconf("SC_CLK_TCK")


def proc_stat(pid: int) -> tuple[int, int]:
    """Return (utime, stime) jiffies for `pid`."""
    raw = Path(f"/proc/{pid}/stat").read_text()
    tail = raw[raw.rfind(")") + 2 :].split()
    # Tail starts at field 3 (state); utime is field 14, stime is field 15.
    return int(tail[11]), int(tail[12])


def proc_status(pid: int) -> dict[str, int]:
    values: dict[str, int] = {}
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            key, _, rest = line.partition(":")
            value = rest.strip().split()
            if value and value[0].isdigit():
                values[key] = int(value[0])
    except FileNotFoundError:
        pass
    return values


def rss_kb(pid: int) -> int:
    # /proc/<pid>/status reports VmRSS and friends in KiB already.
    return proc_status(pid).get("VmRSS", 0)


def hwm_kb(pid: int) -> int:
    return proc_status(pid).get("VmHWM", 0)


def memory_detail(pid: int) -> dict[str, int]:
    status = proc_status(pid)
    return {
        "rss_kb": status.get("VmRSS", 0),
        "hwm_kb": status.get("VmHWM", 0),
        "rss_anon_kb": status.get("RssAnon", 0),
        "rss_file_kb": status.get("RssFile", 0),
        "rss_shmem_kb": status.get("RssShmem", 0),
        "anon_huge_kb": status.get("AnonHugePages", 0),
        "threads": status.get("Threads", 0),
    }


def cpu_seconds(pid: int) -> float:
    user, system = proc_stat(pid)
    return (user + system) / CLK_TCK


def read_thp_mode() -> str:
    try:
        return Path("/sys/kernel/mm/transparent_hugepage/enabled").read_text().strip()
    except OSError:
        return "unknown"


def wait_ready(pid: int, port: int, timeout: float = 180.0) -> float:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=1.0)
            connection.request("GET", "/healthz")
            response = connection.getresponse()
            response.read()
            connection.close()
            if response.status == 200:
                return time.monotonic()
        except (OSError, http.client.HTTPException):
            pass
        if pid and Path(f"/proc/{pid}").exists() is False:
            raise RuntimeError("server exited before becoming ready")
        time.sleep(0.02)
    raise RuntimeError(f"server did not answer /healthz within {timeout:.0f}s")


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def server_env(work: Path, port: int, low_retention: bool) -> dict[str, str]:
    env = os.environ.copy()
    # Allocator options are deployment configuration, not inherited test noise.
    for key in list(env):
        if key.upper().startswith("MIMALLOC_"):
            del env[key]
    if low_retention:
        env["MIMALLOC_ARENA_EAGER_COMMIT"] = "0"
    env.update(
        {
            "APP_NAME": "FileUploader",
            "APP_ENV": "production",
            "APP_DEBUG": "false",
            "APP_KEY": "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "APP_URL": f"http://127.0.0.1:{port}",
            "SERVER_HOST": "127.0.0.1",
            "SERVER_PORT": str(port),
            "SERVER_SHUTDOWN_TIMEOUT": "10",
            "RUST_LOG": "warn",
            "TZ": "UTC",
            "DB_CONNECTION": "sqlite",
            "DATABASE_URL": f"sqlite://{work}/data/bench.sqlite?mode=rwc&journal_mode=wal&synchronous=normal",
            "SESSION_DRIVER": "database",
            "CACHE_STORE": "memory",
            "QUEUE_CONNECTION": "sync",
            "BROADCAST_CONNECTION": "discard",
            "SEED_DEFAULT_S3": "false",
            "MEGA_HOME": str(work / "mega-home"),
            "MEGA_TEMP_DIR": str(work / "mega-temp"),
            "MEGA_AUTO_START_SERVER": "false",
        }
    )
    return env


def spawn(binary: Path, env: dict[str, str]) -> subprocess.Popen:
    log = open(env["_SERVER_LOG"], "ab")
    return subprocess.Popen(
        [str(binary)],
        env=env,
        stdout=log,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )


def stop(process: subprocess.Popen) -> None:
    if process.poll() is not None:
        return
    process.send_signal(signal.SIGTERM)
    try:
        process.wait(timeout=20)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=10)


def idle_windows(pid: int, duration: float, sample_interval: float = 1.0) -> dict:
    start_wall = time.monotonic()
    start_cpu = cpu_seconds(pid)
    start_ctxt = proc_status(pid).get("voluntary_ctxt_switches", 0)
    marks = {60.0: {}, 300.0: {}, duration: {}}
    readings = []
    next_mark = sorted(marks)
    while True:
        elapsed = time.monotonic() - start_wall
        rss = rss_kb(pid)
        status = proc_status(pid)
        readings.append(rss)
        while next_mark and elapsed >= next_mark[0]:
            mark = next_mark.pop(0)
            detail = memory_detail(pid)
            marks[mark] = {
                "elapsed_s": round(elapsed, 2),
                "rss_kb": detail["rss_kb"],
                "rss_anon_kb": detail["rss_anon_kb"],
                "rss_file_kb": detail["rss_file_kb"],
                "anon_huge_kb": detail["anon_huge_kb"],
                "cpu_seconds": round(cpu_seconds(pid) - start_cpu, 3),
                "cpu_pct": round(
                    100.0 * (cpu_seconds(pid) - start_cpu) / max(elapsed, 0.001), 4
                ),
                "voluntary_ctxt_switches": status.get(
                    "voluntary_ctxt_switches", 0
                )
                - start_ctxt,
                "threads": detail["threads"],
            }
        if elapsed >= duration:
            break
        time.sleep(sample_interval)
    order = [60.0, 300.0, duration]
    return {
        "rss_kb_min": min(readings),
        "rss_kb_mean": int(statistics.mean(readings)),
        "rss_kb_max": max(readings),
        "windows": {f"idle_{int(mark)}s": marks[mark] for mark in order},
    }


class LoadSampler(threading.Thread):
    def __init__(self, pid: int):
        super().__init__(daemon=True)
        self.pid = pid
        self.rss: list[int] = []
        self.stop_flag = threading.Event()

    def run(self) -> None:
        while not self.stop_flag.wait(0.25):
            self.rss.append(rss_kb(self.pid))

    def finish(self) -> int:
        self.stop_flag.set()
        self.join(timeout=2)
        return max(self.rss) if self.rss else 0


def load_scenario(pid: int, port: int, concurrency: int, duration: float) -> dict:
    latencies: list[float] = []
    errors = 0
    lock = threading.Lock()
    start_gate = threading.Event()

    def worker() -> None:
        nonlocal errors
        connection = None
        while not start_gate.is_set():
            time.sleep(0.001)
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            if connection is None:
                connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
            started = time.perf_counter()
            try:
                connection.request("GET", "/healthz")
                response = connection.getresponse()
                response.read()
                elapsed = (time.perf_counter() - started) * 1000.0
                with lock:
                    if response.status != 200:
                        errors += 1
                    else:
                        latencies.append(elapsed)
                if response.will_close:
                    connection.close()
                    connection = None
            except (OSError, http.client.HTTPException):
                with lock:
                    errors += 1
                if connection is not None:
                    connection.close()
                connection = None
                time.sleep(0.005)
        if connection is not None:
            connection.close()

    threads = [threading.Thread(target=worker, daemon=True) for _ in range(concurrency)]
    for thread in threads:
        thread.start()
    # Warm the connection pool and code paths before the measured window.
    load_window(port, min(concurrency, 6), 1.0)
    sampler = LoadSampler(pid)
    sampler.start()
    cpu_before = cpu_seconds(pid)
    wall_before = time.monotonic()
    start_gate.set()
    for thread in threads:
        thread.join(timeout=duration + 30)
    wall = time.monotonic() - wall_before
    cpu = cpu_seconds(pid) - cpu_before
    peak = sampler.finish()

    latencies.sort()
    total = len(latencies) + errors

    def percentile(value: float) -> float:
        if not latencies:
            return 0.0
        index = min(len(latencies) - 1, max(0, round(value * (len(latencies) - 1))))
        return round(latencies[index], 3)

    return {
        "concurrency": concurrency,
        "duration_s": round(wall, 2),
        "requests": total,
        "throughput_rps": round(total / max(wall, 0.001), 1),
        "p50_ms": percentile(0.50),
        "p95_ms": percentile(0.95),
        "p99_ms": percentile(0.99),
        "error_rate": round(errors / max(total, 1), 5),
        "server_cpu_pct": round(100.0 * cpu / max(wall, 0.001), 2),
        "rss_kb_sampled_max": peak,
    }


def load_window(port: int, concurrency: int, duration: float) -> None:
    stop_at = time.monotonic() + duration

    def worker() -> None:
        connection = None
        while time.monotonic() < stop_at:
            if connection is None:
                connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
            try:
                connection.request("GET", "/healthz")
                response = connection.getresponse()
                response.read()
                if response.will_close:
                    connection.close()
                    connection = None
            except (OSError, http.client.HTTPException):
                if connection is not None:
                    connection.close()
                connection = None
                time.sleep(0.005)
        if connection is not None:
            connection.close()

    threads = [threading.Thread(target=worker, daemon=True) for _ in range(concurrency)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=duration + 10)


def allocator_probe(binary: Path, base_env: dict[str, str]) -> dict[str, dict]:
    """Measure idle RSS for a few mimalloc settings on fresh processes.

    The main measurement always runs with the environment the deployment uses.
    These variants only answer whether allocator retention, transparent huge
    pages or eager commit dominate idle RSS; they are not part of the before/
    after comparison unless the deployment adopts one of them.
    """
    variants = {
        "default": {},
        "purge_delay_0": {"MIMALLOC_PURGE_DELAY": "0"},
        "no_arena_eager_commit": {"MIMALLOC_ARENA_EAGER_COMMIT": "0"},
        "page_commit_on_demand": {"MIMALLOC_PAGE_COMMIT_ON_DEMAND": "1"},
        "no_thp": {"MIMALLOC_ALLOW_THP": "0"},
        "low_retention": {
            "MIMALLOC_ALLOW_THP": "0",
            "MIMALLOC_ARENA_EAGER_COMMIT": "0",
            "MIMALLOC_PURGE_DELAY": "0",
        },
    }
    results: dict[str, dict] = {}
    for name, extra in variants.items():
        port = free_port()
        env = base_env.copy()
        for key in list(env):
            if key.upper().startswith("MIMALLOC_"):
                del env[key]
        env.update(extra)
        env["SERVER_PORT"] = str(port)
        env["APP_URL"] = f"http://127.0.0.1:{port}"
        process = spawn(binary, env)
        try:
            wait_ready(process.pid, port)
            time.sleep(3)
            startup = memory_detail(process.pid)
            # Exercise allocations, then idle long enough for the purge delay.
            load_window(port, 8, 2.0)
            time.sleep(10)
            after = memory_detail(process.pid)
            results[name] = {
                "env": extra,
                "startup": startup,
                "after_light_load_idle": after,
            }
        finally:
            stop(process)
    return results


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default="target/release/fileuploader")
    parser.add_argument("--json", default="benchmark.json")
    parser.add_argument("--idle-seconds", type=float, default=900.0)
    parser.add_argument("--load-seconds", type=float, default=10.0)
    parser.add_argument("--workdir", default=None)
    parser.add_argument(
        "--mimalloc-low-retention",
        action="store_true",
        help="run the server with MIMALLOC_ARENA_EAGER_COMMIT=0",
    )
    parser.add_argument(
        "--skip-allocator-probe",
        action="store_true",
        help="skip the extra fresh-process allocator variants",
    )
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.is_file():
        print(f"missing binary: {binary}", file=sys.stderr)
        return 2

    work = Path(args.workdir or tempfile.mkdtemp(prefix="fileuploader-bench-"))
    if work.exists() and args.workdir is None:
        shutil.rmtree(work)
    (work / "data").mkdir(parents=True, exist_ok=True)
    (work / "mega-home").mkdir(parents=True, exist_ok=True)
    (work / "mega-temp").mkdir(parents=True, exist_ok=True)
    port = free_port()

    env = server_env(work, port, args.mimalloc_low_retention)
    env["_SERVER_LOG"] = str(work / "server.log")
    result: dict = {
        "commit": os.environ.get("GITHUB_SHA", ""),
        "runner": os.environ.get("RUNNER_NAME", ""),
        "cpu_count": os.cpu_count(),
        "kernel": os.uname().release,
        "thp_mode": read_thp_mode(),
        "mimalloc_low_retention": args.mimalloc_low_retention,
        "binary_bytes": binary.stat().st_size,
        "idle_seconds": args.idle_seconds,
        "load_seconds": args.load_seconds,
    }

    process = spawn(binary, env)
    try:
        started = time.monotonic()
        wait_ready(process.pid, port)
        result["cold_start_ms"] = round((time.monotonic() - started) * 1000.0, 1)
        result["cold_start_rss_kb"] = rss_kb(process.pid)
        time.sleep(3)

        stop(process)
        process = spawn(binary, env)
        started = time.monotonic()
        wait_ready(process.pid, port)
        result["warm_start_ms"] = round((time.monotonic() - started) * 1000.0, 1)
        result["warm_start_rss_kb"] = rss_kb(process.pid)

        result["idle"] = idle_windows(process.pid, args.idle_seconds)
        result["idle_detail_15m"] = memory_detail(process.pid)
        result["idle_rss_after_15m_kb"] = rss_kb(process.pid)
        result["peak_rss_idle_kb"] = hwm_kb(process.pid)

        result["load"] = {}
        for name, concurrency in [
            ("light", 1),
            ("normal", 4),
            ("high", 16),
            ("concurrent", 32),
        ]:
            result["load"][name] = load_scenario(
                process.pid, port, concurrency, args.load_seconds
            )

        result["peak_rss_kb"] = hwm_kb(process.pid)
        time.sleep(30)
        result["recovery_rss_kb"] = rss_kb(process.pid)
        result["recovery_hwm_kb"] = hwm_kb(process.pid)
        result["threads_after_load"] = proc_status(process.pid).get("Threads", 0)
    finally:
        stop(process)

    if not args.skip_allocator_probe:
        result["allocator_probe"] = allocator_probe(binary, env)

    Path(args.json).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
