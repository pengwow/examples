#!/usr/bin/env python3
"""Measure one macOS process's Metal GPU time while running a command.

This is a zero-dependency, macOS-only diagnostic. It polls the IORegistry's
AGXDeviceUserClient nodes, whose AppUsage entries expose the accumulated GPU
time for each process that has submitted Metal work. Unlike the global "Device
Utilization %" field, these counters can be attributed to a specific PID.

Usage:
    python3 tools/gpu_probe.py --label render-3000 --out-dir docs/gpu-results \\
        -- ./target/debug/gpu_lab --shapes 3000 --seconds 6 --warmup 2 \\
        --out docs/gpu-results/render-3000.json

The sampled process is started as a child. Its stdout and stderr go to
probe-<label>.log. A JSON summary with the raw time series is written to
probe-<label>.json. Ensure the duration covers warm-up plus measurement.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

CLIENT_HEADER = "+-o AGXDeviceUserClient"
CREATOR_RE = re.compile(r'"IOUserClientCreator"\s*=\s*"pid\s+(\d+),\s*([^"]+)"')
GPU_TIME_RE = re.compile(r'"accumulatedGPUTime"\s*=\s*(\d+)')
API_RE = re.compile(r'"API"\s*=\s*"([^"]+)"')
GLOBAL_UTIL_RE = re.compile(r'"Device Utilization %"\s*=\s*(\d+)')


def read_process_gpu_clients(pid: int) -> dict:
    """Return matching AGXDeviceUserClient blocks and summed GPU time in ns."""
    output = subprocess.check_output(
        ["ioreg", "-l", "-w0", "-r", "-c", "AGXDeviceUserClient"],
        text=True,
        stderr=subprocess.DEVNULL,
    )
    matched: list[str] = []
    accelerated_ns = 0
    api_names: set[str] = set()
    for block in output.split(CLIENT_HEADER)[1:]:
        creator = CREATOR_RE.search(block)
        if not creator or int(creator.group(1)) != pid:
            continue
        matched.append(block.strip())
        api_names.update(API_RE.findall(block))
        accelerated_ns += sum(int(value) for value in GPU_TIME_RE.findall(block))
    return {
        "matched_blocks": len(matched),
        "accelerated_gpu_ns": accelerated_ns if matched else None,
        "apis": sorted(api_names),
        "raw_blocks": matched,
    }


def read_global_gpu_utilization() -> int | None:
    """Global GPU utilization is ambient and NOT attributable to one process."""
    try:
        output = subprocess.check_output(
            ["ioreg", "-r", "-d", "1", "-c", "IOAccelerator"],
            text=True,
            stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    match = GLOBAL_UTIL_RE.search(output)
    return int(match.group(1)) if match else None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--label", required=True, help="label for output file names")
    parser.add_argument("--out-dir", default="docs/gpu-results")
    parser.add_argument("--interval", type=float, default=0.15, help="poll interval in seconds")
    parser.add_argument("--global-util", action="store_true", help="also poll ambient system GPU utilization")
    parser.add_argument("command", nargs=argparse.REMAINDER, help="command to run (may follow --)")
    args = parser.parse_args()

    command = list(args.command)
    if command and command[0] == "--":
        command = command[1:]
    if not command:
        parser.error("a command is required after --")

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    log_path = out_dir / f"probe-{args.label}.log"
    summary_path = out_dir / f"probe-{args.label}.json"
    raw_path = out_dir / f"ioreg-{args.label}.txt"

    started_utc = datetime.now(timezone.utc).isoformat()
    t0 = time.monotonic()
    samples: list[dict] = []
    raw_blocks_at_best_sample: list[str] | None = None
    raw_blocks_sample_t: float | None = None
    best_observed_gpu_ns = -1

    with log_path.open("w", encoding="utf-8") as log:
        process = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, text=True)
        print(f"probe: started pid={process.pid} log={log_path}", flush=True)

        while True:
            t_before = time.monotonic()
            reading = read_process_gpu_clients(process.pid)
            t_after = time.monotonic()
            if (
                reading["matched_blocks"]
                and reading["accelerated_gpu_ns"] is not None
                and reading["accelerated_gpu_ns"] > best_observed_gpu_ns
            ):
                # Prefer a live block that actually contains a Metal AppUsage
                # entry; the very first client-created sample can be empty.
                best_observed_gpu_ns = reading["accelerated_gpu_ns"]
                raw_blocks_at_best_sample = reading["raw_blocks"]
                raw_blocks_sample_t = round((t_before + t_after) / 2 - t0, 4)
            usage = read_global_gpu_utilization() if args.global_util else None
            sample = {
                "t_s": round((t_before + t_after) / 2 - t0, 4),
                "poll_cost_ms": round((t_after - t_before) * 1000, 2),
                "clients": reading["matched_blocks"],
                "gpu_ns": reading["accelerated_gpu_ns"],
                "apis": reading["apis"],
            }
            if usage is not None:
                sample["global_device_util_pct"] = usage
            samples.append(sample)
            if process.poll() is not None:
                break
            time.sleep(max(0.0, args.interval - (time.monotonic() - t_before)))

        exit_code = process.wait()

    valid = [s for s in samples if s["gpu_ns"] is not None]
    elapsed_wall_s = (time.monotonic() - t0)
    delta_gpu_ms = None
    sampled_wall_ms = None
    gpu_busy_ratio = None
    if len(valid) >= 2:
        delta_gpu_ns = valid[-1]["gpu_ns"] - valid[0]["gpu_ns"]
        sampled_wall_ns = round((valid[-1]["t_s"] - valid[0]["t_s"]) * 1e9)
        delta_gpu_ms = round(delta_gpu_ns / 1e6, 3)
        sampled_wall_ms = round(sampled_wall_ns / 1e6, 3)
        if sampled_wall_ns > 0:
            gpu_busy_ratio = round(delta_gpu_ns / sampled_wall_ns, 5)

    if raw_blocks_at_best_sample is not None:
        raw_path.write_text(
            "Raw ioreg AGXDeviceUserClient blocks for the sampled process, "
            "at the sample with the largest nonzero accumulated GPU time.\n"
            f"Sample time: {raw_blocks_sample_t} s after probe start.\n"
            "Source: ioreg -l -w0 -r -c AGXDeviceUserClient\n\n"
            + "\n\n".join(raw_blocks_at_best_sample)
            + "\n",
            encoding="utf-8",
        )

    summary = {
        "schema": 1,
        "label": args.label,
        "started_utc": started_utc,
        "pid": process.pid,
        "command": command,
        "exit_code": exit_code,
        "wall_s": round(elapsed_wall_s, 3),
        "poll_interval_s": args.interval,
        "samples_total": len(samples),
        "samples_with_client": len(valid),
        "apis": sorted({api for s in samples for api in s["apis"]}),
        "first_gpu_ns": valid[0]["gpu_ns"] if valid else None,
        "last_gpu_ns": valid[-1]["gpu_ns"] if valid else None,
        "delta_gpu_ms": delta_gpu_ms,
        "sampled_wall_ms": sampled_wall_ms,
        "gpu_busy_ratio_in_sampled_window": gpu_busy_ratio,
        "raw_evidence_sample_t_s": raw_blocks_sample_t,
        "max_global_device_util_pct": (
            max(s["global_device_util_pct"] for s in samples if "global_device_util_pct" in s)
            if args.global_util
            else None
        ),
        "note": (
            "gpu_busy_ratio is delta(accumulatedGPUTime) / sampled wall time for this PID only. "
            "It measures GPU execution busy time attributable to the process, not frame latency, "
            "display FPS, or global system GPU utilization. The first and last samples are taken "
            "while the process is alive; tiny lead-in/lead-out intervals are not covered."
        ),
        "samples": samples,
    }
    summary_path.write_text(json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(
        f"probe: exit={exit_code} samples={len(valid)}/{len(samples)} "
        f"delta_gpu_ms={delta_gpu_ms} sampled_wall_ms={sampled_wall_ms} "
        f"busy_ratio={gpu_busy_ratio} summary={summary_path}",
        flush=True,
    )
    if exit_code != 0:
        print(f"probe: child failed; inspect {log_path}", file=sys.stderr)
    return 0 if exit_code == 0 else exit_code


if __name__ == "__main__":
    raise SystemExit(main())
