#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <baseline.json> <current.json> [--threshold <pct>] [--fail-on-regression] [--metric <auto|min|p50>]" >&2
  exit 1
fi

BASELINE="$1"
CURRENT="$2"
shift 2

THRESHOLD="5"
FAIL_ON_REGRESSION="false"
METRIC_MODE="auto"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --threshold)
      THRESHOLD="$2"
      shift 2
      ;;
    --fail-on-regression)
      FAIL_ON_REGRESSION="true"
      shift 1
      ;;
    --metric)
      METRIC_MODE="$2"
      shift 2
      ;;
    -h|--help)
      echo "Usage: $0 <baseline.json> <current.json> [--threshold <pct>] [--fail-on-regression] [--metric <auto|min|p50>]" >&2
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

python3 - "${BASELINE}" "${CURRENT}" "${THRESHOLD}" "${FAIL_ON_REGRESSION}" "${METRIC_MODE}" <<'PY'
import json
import signal
import sys

if hasattr(signal, "SIGPIPE"):
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)

baseline_path, current_path, threshold_str, fail_str, metric_mode = sys.argv[1:6]
threshold = float(threshold_str)
fail_on_regression = fail_str == "true"

if metric_mode not in {"auto", "min", "p50"}:
    print(f"Invalid --metric value: {metric_mode} (expected auto, min, or p50)", file=sys.stderr)
    sys.exit(2)

with open(baseline_path, encoding="utf-8") as f:
    base = json.load(f)
with open(current_path, encoding="utf-8") as f:
    curr = json.load(f)


def fmt_meta(doc: dict) -> str:
    commit = doc.get("commit", "?")
    branch = doc.get("branch")
    variant = doc.get("variant") or doc.get("tag")
    dirty = doc.get("dirty")
    ts = doc.get("timestamp", "?")
    parts = [commit]
    if branch:
        parts.append(branch)
    if variant:
        parts.append(f"tag={variant}")
    if dirty is True:
        parts.append("dirty")
    return f"{' '.join(parts)} ({ts})"


def host_loaded(doc: dict) -> tuple[bool, str]:
    host = doc.get("host") or {}
    cores = host.get("cores")
    l0 = host.get("load1_start")
    l1 = host.get("load1_end")
    if isinstance(cores, (int, float)) and cores > 0:
        peak = max(
            l0 if isinstance(l0, (int, float)) else 0.0,
            l1 if isinstance(l1, (int, float)) else 0.0,
        )
        return peak > cores, f"load1={l0}->{l1} on {int(cores)} cores"
    return False, "host load unavailable"


base_loaded, base_load_desc = host_loaded(base)
curr_loaded, curr_load_desc = host_loaded(curr)
high_load = base_loaded or curr_loaded

effective_mode = "min" if (metric_mode == "auto" and high_load) else ("p50" if metric_mode == "auto" else metric_mode)

print(f"Baseline: {fmt_meta(base)}")
print(f"Current:  {fmt_meta(curr)}")
print(f"Gate:     threshold={threshold:g}% mode={effective_mode} fail_on_regression={fail_on_regression}")
if high_load:
    print(
        f"WARNING:  High host load detected (baseline: {base_load_desc}; current: {curr_load_desc}). "
        f"Wall-clock p50/p95/mean may reflect contention; auto-comparing regressions on min_ms and load-independent metrics."
    )
print()
print("| Scenario | Metric | Baseline | Current | Delta | Status |")
print("| --- | --- | ---: | ---: | ---: | --- |")

INFO_METRICS = {"n", "bytes", "fixtures"}
LOAD_INDEPENDENT_METRICS = {
    "cpu_min_ms",
    "cpu_p50_ms",
    "cpu_mean_ms",
    "peak_rss_kb",
    "binary_size_bytes",
    "app_binary_size_bytes",
}
WALL_CLOCK_METRICS = {"min_ms", "p50_ms", "median_ms", "p95_ms", "max_ms", "mean_ms", "per_fixture_us"}


def is_higher_better(metric: str) -> bool:
    return (
        metric.startswith("throughput_")
        or metric.endswith("_ops_sec")
        or metric.endswith("_per_sec")
        or metric.endswith("_rate")
        or metric == "fps"
    )


def normalize_metrics(raw: dict) -> dict:
    out = dict(raw)
    if "median_ms" in out and "p50_ms" not in out:
        out["p50_ms"] = out.pop("median_ms")
    return out


def is_gated_metric(metric: str, scenario_metrics: set[str]) -> bool:
    if metric in INFO_METRICS:
        return False
    if metric in LOAD_INDEPENDENT_METRICS:
        return metric in {"cpu_min_ms", "peak_rss_kb", "binary_size_bytes", "app_binary_size_bytes"} or (
            effective_mode == "p50" and metric == "cpu_p50_ms"
        )
    if effective_mode == "min":
        if "min_ms" in scenario_metrics:
            return metric == "min_ms"
        return metric in {"p50_ms", "median_ms"}
    if "p50_ms" in scenario_metrics:
        return metric == "p50_ms"
    return metric in {"min_ms", "median_ms"} or is_higher_better(metric)


base_scenarios = base.get("scenarios", {})
curr_scenarios = curr.get("scenarios", {})
all_scenarios = sorted(set(base_scenarios) | set(curr_scenarios))

regressions = []

for scenario in all_scenarios:
    b_metrics = normalize_metrics(base_scenarios.get(scenario, {}))
    c_metrics = normalize_metrics(curr_scenarios.get(scenario, {}))
    common_keys = sorted(set(b_metrics) & set(c_metrics))
    common_set = set(common_keys)
    for metric in common_keys:
        bv = b_metrics.get(metric)
        cv = c_metrics.get(metric)
        if not isinstance(bv, (int, float)) or not isinstance(cv, (int, float)):
            continue
        if metric in INFO_METRICS:
            delta_str = "0.0%" if bv == cv else f"{cv - bv:+}"
            status = "ok"
        else:
            higher_better = is_higher_better(metric)
            if bv == 0:
                pct = 0.0 if cv == 0 else 100.0
            else:
                pct = ((cv - bv) / bv) * 100.0
            delta_str = f"{pct:+.1f}%"
            regressed_metric = pct < -threshold if higher_better else pct > threshold
            gated = is_gated_metric(metric, common_set)
            if regressed_metric:
                if gated:
                    regressions.append((scenario, metric, bv, cv, delta_str))
                    status = "REGRESSION"
                elif high_load and (metric in WALL_CLOCK_METRICS or higher_better):
                    status = "loaded (ignored)"
                else:
                    status = "slower"
            elif abs(pct) < 2.0:
                status = "same"
            elif (pct > 0 and higher_better) or (pct < 0 and not higher_better):
                status = "faster"
            else:
                status = "slower"
        print(f"| `{scenario}` | `{metric}` | {bv} | {cv} | {delta_str} | {status} |")

if regressions:
    print()
    print(f"Regressions exceeding {threshold:g}% ({len(regressions)}):")
    for scenario, metric, bv, cv, delta_str in regressions:
        print(f"  - {scenario}.{metric}: {bv} -> {cv} ({delta_str})")
    if fail_on_regression:
        sys.exit(1)
PY
