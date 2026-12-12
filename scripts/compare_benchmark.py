#!/usr/bin/env python3
"""Compare two `scripts/benchmark.py` result documents.

The thresholds are deliberately generous: GitHub's shared runners add noise and
a regression report must not turn into a flaky required check. The script prints
a table, emits GitHub warning annotations for suspicious changes, and writes the
same table to $GITHUB_STEP_SUMMARY when that variable is set.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

MIB = 1024

# metric, unit, lower_is_better, relative_threshold, absolute_floor
CHECKS = [
    ("cold_start_ms", "ms", True, None, 200.0),
    ("warm_start_ms", "ms", True, None, 150.0),
    ("idle_rss_after_15m_kb", "kb", True, 0.10, 8 * MIB),
    ("peak_rss_kb", "kb", True, 0.15, 16 * MIB),
    ("recovery_rss_kb", "kb", True, 0.12, 12 * MIB),
    ("idle.windows.idle_60s.cpu_pct", "pct", True, None, 0.20),
    ("idle.windows.idle_900s.cpu_pct", "pct", True, None, 0.10),
    ("idle.windows.idle_60s.voluntary_ctxt_switches", "count", True, None, 120),
    ("load.light.throughput_rps", "rps", False, 0.20, None),
    ("load.normal.throughput_rps", "rps", False, 0.20, None),
    ("load.high.throughput_rps", "rps", False, 0.20, None),
    ("load.normal.p95_ms", "ms", True, 0.30, None),
    ("load.high.p95_ms", "ms", True, 0.30, None),
    ("load.concurrent.error_rate", "ratio", True, None, 0.005),
]


def number(document: dict, path: str) -> float | None:
    node: object = document
    for part in path.split("."):
        if not isinstance(node, dict) or part not in node:
            return None
        node = node[part]
    if isinstance(node, (int, float)):
        return float(node)
    return None


def fmt(value: float | None, unit: str) -> str:
    if value is None:
        return "-"
    if unit == "kb":
        return f"{value / MIB:.1f} MiB"
    if unit == "ms":
        return f"{value:.1f} ms"
    if unit == "pct":
        return f"{value:.2f}%"
    if unit == "rps":
        return f"{value:.1f}/s"
    if unit == "ratio":
        return f"{value:.4f}"
    return f"{value:.0f}"


def compare(
    baseline: dict,
    current: dict,
    label: str,
    unit: str,
    lower_is_better: bool,
    relative_threshold: float | None,
    absolute_floor: float | None,
) -> tuple[str | None, str | None]:
    before = number(baseline, label)
    after = number(current, label)
    if before is None or after is None:
        return None, None
    delta = after - before
    pct = (delta / before * 100.0) if before else 0.0
    worsening = delta if lower_is_better else -delta
    allowed = max(abs(before) * (relative_threshold or 0.0), absolute_floor or 0.0)
    verdict = "ok"
    if worsening > allowed:
        verdict = "REGRESSION"
    elif worsening > 0:
        verdict = "slower"
    row = (
        f"| {label} | {fmt(before, unit)} | {fmt(after, unit)} | "
        f"{pct:+.1f}% | {verdict} |"
    )
    if verdict == "REGRESSION":
        return row, (
            f"{label} regressed from {fmt(before, unit)} to {fmt(after, unit)} "
            f"({pct:+.1f}%); allowed change {fmt(allowed, unit)}."
        )
    return row, None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("baseline")
    parser.add_argument("current")
    parser.add_argument("--allow-regression", action="store_true")
    args = parser.parse_args()

    baseline = json.loads(Path(args.baseline).read_text())
    current = json.loads(Path(args.current).read_text())

    rows: list[str] = []
    warnings: list[str] = []
    for label, unit, lower, relative, floor in CHECKS:
        row, warning = compare(baseline, current, label, unit, lower, relative, floor)
        if row:
            rows.append(row)
        if warning:
            warnings.append(warning)

    table = [
        "| Metric | Baseline | Current | Change | Verdict |",
        "|---|---:|---:|---:|---|",
        *rows,
    ]
    text = "\n".join(table)
    print(text)
    for warning in warnings:
        print(f"::warning title=Performance regression::{warning}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as handle:
            handle.write("### Performance comparison\n\n")
            handle.write(text + "\n")
            for warning in warnings:
                handle.write(f"\n- **Regression:** {warning}\n")

    if warnings and not args.allow_regression:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
