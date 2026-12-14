#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
RUNNER_MANIFEST="${SCRIPT_DIR}/bench-runner/Cargo.toml"
RUNNER_BIN="${SCRIPT_DIR}/bench-runner/target/release/murmur-bench-runner"
APP_BIN="${REPO_ROOT}/apps/desktop/src-tauri/target/release/murmur"

OUTPUT_PATH=""
STARTUP_RUNS=15
TAG="default"

while [[ $# -gt 0 ]]; do
  case "$1" in
    -o|--output)
      OUTPUT_PATH="$2"
      shift 2
      ;;
    --tag|--variant)
      TAG="$2"
      shift 2
      ;;
    --startup-runs)
      STARTUP_RUNS="$2"
      shift 2
      ;;
    -h|--help)
      echo "Usage: $0 [-o|--output <file.json>] [--tag <name>] [--startup-runs <n>]" >&2
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

cargo build --release --quiet --manifest-path "${RUNNER_MANIFEST}"

COMMIT="$(git -C "${REPO_ROOT}" rev-parse --short HEAD 2>/dev/null || echo "unknown")"
BRANCH="$(git -C "${REPO_ROOT}" rev-parse --abbrev-ref HEAD 2>/dev/null || echo "unknown")"
if [[ -n "$(git -C "${REPO_ROOT}" status --porcelain 2>/dev/null || true)" ]]; then
  DIRTY="true"
else
  DIRTY="false"
fi
KERNEL="$(uname -sr 2>/dev/null || echo "unknown")"
RUSTC_VER="$(rustc --version 2>/dev/null || echo "rustc unknown")"
PY_VER="$(python3 --version 2>/dev/null || echo "python3 unknown")"
RUNTIME="${RUSTC_VER} / ${PY_VER}"
TIMESTAMP="$(date -u +"%Y-%m-%dT%H:%M:%SZ")"

export MURMUR_REPO_ROOT="${REPO_ROOT}"

FINAL_JSON="$(python3 - "${RUNNER_BIN}" "${APP_BIN}" "${COMMIT}" "${BRANCH}" "${DIRTY}" "${TAG}" "${TIMESTAMP}" "${KERNEL}" "${RUNTIME}" "${STARTUP_RUNS}" <<'PY'
import json
import math
import os
import resource
import subprocess
import sys
import time

(
    runner_bin,
    app_bin,
    commit,
    branch,
    dirty_str,
    tag,
    timestamp,
    kernel,
    runtime,
    startup_runs_str,
) = sys.argv[1:11]

startup_runs = int(startup_runs_str)
dirty = dirty_str == "true"
cores = os.cpu_count() or 1


def read_load1() -> float:
    try:
        return round(os.getloadavg()[0], 2)
    except OSError:
        return 0.0


def round3(v: float) -> float:
    return round(v, 3)


load1_start = read_load1()

proc = subprocess.run([runner_bin], capture_output=True, text=True, check=True)
scenarios = json.loads(proc.stdout)

subprocess.run([runner_bin, "--startup-only"], check=True)
samples = []
r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
for _ in range(startup_runs):
    t0 = time.perf_counter()
    subprocess.run([runner_bin, "--startup-only"], check=True)
    samples.append((time.perf_counter() - t0) * 1000.0)
r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
cpu_total_ms = ((r1.ru_utime - r0.ru_utime) + (r1.ru_stime - r0.ru_stime)) * 1000.0

load1_end = read_load1()

samples.sort()
n = len(samples)
p95_idx = min(n - 1, max(0, math.ceil(n * 0.95) - 1))
scenarios["startup_cold"] = {
    "min_ms": round3(samples[0]),
    "p50_ms": round3(samples[n // 2]),
    "p95_ms": round3(samples[p95_idx]),
    "max_ms": round3(samples[-1]),
    "mean_ms": round3(sum(samples) / n),
    "cpu_mean_ms": round3(cpu_total_ms / n),
    "n": n,
}

binary_metrics = {
    "binary_size_bytes": os.path.getsize(runner_bin),
}
if os.path.isfile(app_bin):
    binary_metrics["app_binary_size_bytes"] = os.path.getsize(app_bin)
scenarios["binary"] = binary_metrics

result = {
    "commit": commit,
    "branch": branch,
    "dirty": dirty,
    "variant": tag,
    "tag": tag,
    "timestamp": timestamp,
    "host": {
        "cores": cores,
        "load1_start": load1_start,
        "load1_end": load1_end,
        "kernel": kernel,
        "runtime": runtime,
    },
    "scenarios": scenarios,
}
print(json.dumps(result, indent=2, sort_keys=False))
PY
)"

if [[ -n "${OUTPUT_PATH}" ]]; then
  mkdir -p "$(dirname "${OUTPUT_PATH}")"
  printf '%s\n' "${FINAL_JSON}" > "${OUTPUT_PATH}"
  echo "Wrote benchmark results to ${OUTPUT_PATH}" >&2
else
  printf '%s\n' "${FINAL_JSON}"
fi
