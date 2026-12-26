#!/usr/bin/env python3
"""Monitor live RAM, threads, glibc arenas, and cache events for the installed Mimick Flatpak."""

import argparse
import contextlib
import csv
import datetime
import os
import sys
import time
from pathlib import Path
from typing import TextIO

LOG_PATH = Path.home() / ".var/app/dev.nicx.mimick/cache/mimick/mimick_rCURRENT.log"
INTERESTING = (
    "Library window closing",
    "LibraryWindowUi dropped",
    "Thumbnail cache",
    "ThumbnailCache memory budget",
)
STATUS_FIELDS = frozenset(
    ("VmRSS", "RssAnon", "RssFile", "RssShmem", "VmHWM", "VmSize", "Threads")
)
CSV_FIELDS = (
    "time", "pid", "rss_mb", "anon_mb", "file_mb", "hwm_mb",
    "heap_mb", "arenas", "arenas_mb", "threads", "tokio", "glycin_mb",
)


def read_text_or_empty(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def find_mimick_pids() -> tuple[list[int], list[int]]:
    """Return (mimick_pids, glycin_pids) from /proc."""
    mimick, glycin = [], []
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        pid = int(entry)
        comm = read_text_or_empty(Path(f"/proc/{pid}/comm")).strip()
        if comm == "mimick":
            mimick.append(pid)
        elif "glycin-image-rs" in read_text_or_empty(Path(f"/proc/{pid}/cmdline")):
            glycin.append(pid)
    return sorted(mimick), sorted(glycin)


def read_status_kb(pid: int) -> dict[str, int]:
    """Read key memory and thread fields from /proc/<pid>/status."""
    out: dict[str, int] = {}
    for line in Path(f"/proc/{pid}/status").read_text(encoding="utf-8").splitlines():
        key, _, rest = line.partition(":")
        if key in STATUS_FIELDS:
            out[key] = int(rest.strip().split()[0])
    return out


def count_tokio_threads(pid: int) -> int:
    """Count threads named tokio-rt-worker inside pid."""
    task_dir = Path(f"/proc/{pid}/task")
    return sum(
        1
        for tid in os.listdir(task_dir)
        if read_text_or_empty(task_dir / tid / "comm").strip() == "tokio-rt-worker"
    )


def classify_smaps_header(line: str) -> str:
    parts = line.split(None, 5)
    name = parts[5].strip() if len(parts) > 5 else "[anon]"
    if name.startswith("[heap]"):
        return "heap"
    return "anon" if parts[1].startswith("rw") and not name.startswith("/") else ""


def is_smaps_header(line: str) -> bool:
    toks = line.split()
    return len(toks) >= 5 and "-" in toks[0] and ":" not in toks[0]


def record_region(kind: str, rss_kb: int, arenas_kb: list[int], heap_kb: int) -> int:
    if kind == "heap":
        return heap_kb + rss_kb
    if kind == "anon" and rss_kb >= 1024:
        arenas_kb.append(rss_kb)
    return heap_kb


def measure_anon_arenas(pid: int) -> tuple[int, float, float]:
    """Return (secondary_arena_count>=1M, secondary_mb, heap_mb) from /proc/<pid>/smaps."""
    heap_kb = 0
    arenas_kb: list[int] = []
    kind, cur_rss = "", 0
    for line in Path(f"/proc/{pid}/smaps").read_text(encoding="utf-8").splitlines():
        if is_smaps_header(line):
            heap_kb = record_region(kind, cur_rss, arenas_kb, heap_kb)
            kind, cur_rss = classify_smaps_header(line), 0
        elif kind and line.startswith("Rss:"):
            cur_rss = int(line.split()[1])
    heap_kb = record_region(kind, cur_rss, arenas_kb, heap_kb)
    return len(arenas_kb), sum(arenas_kb) / 1024.0, heap_kb / 1024.0


def sum_rss_mb(pids: list[int]) -> float:
    total_kb = 0
    for pid in pids:
        with contextlib.suppress(OSError):
            total_kb += read_status_kb(pid).get("VmRSS", 0)
    return total_kb / 1024.0


def tail_log_events(offset: int) -> tuple[int, list[str]]:
    """Read any new lifecycle/cache lines from the Flatpak log file."""
    if not LOG_PATH.exists():
        return offset, []
    offset = 0 if LOG_PATH.stat().st_size < offset else offset
    with LOG_PATH.open("r", encoding="utf-8", errors="replace") as fh:
        fh.seek(offset)
        events = [line.strip() for line in fh if any(tag in line for tag in INTERESTING)]
        return fh.tell(), events


def current_clock_time() -> str:
    return datetime.datetime.now().time().isoformat(timespec="seconds")


def snapshot(pid: int, glycin_pids: list[int]) -> dict[str, object]:
    st = read_status_kb(pid)
    arena_cnt, arena_mb, heap_mb = measure_anon_arenas(pid)
    return {
        "time": current_clock_time(),
        "pid": pid,
        "rss_mb": round(st.get("VmRSS", 0) / 1024.0, 1),
        "anon_mb": round(st.get("RssAnon", 0) / 1024.0, 1),
        "file_mb": round(st.get("RssFile", 0) / 1024.0, 1),
        "hwm_mb": round(st.get("VmHWM", 0) / 1024.0, 1),
        "heap_mb": round(heap_mb, 1),
        "arenas": arena_cnt,
        "arenas_mb": round(arena_mb, 1),
        "threads": st.get("Threads", 0),
        "tokio": count_tokio_threads(pid),
        "glycin_mb": round(sum_rss_mb(glycin_pids), 1),
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--interval", type=float, default=2.0, help="Seconds between samples")
    parser.add_argument("--count", type=int, default=0, help="Stop after N samples (0 = forever)")
    parser.add_argument("--once", action="store_true", help="Print one sample and exit")
    parser.add_argument("--csv", type=Path, help="Optional CSV output path")
    return parser.parse_args()


def print_sample(writer: csv.DictWriter | None, csv_fh: TextIO | None) -> None:
    mimick_pids, glycin_pids = find_mimick_pids()
    if not mimick_pids:
        print(f"{current_clock_time()}  waiting for mimick Flatpak process...")
        return
    for pid in mimick_pids:
        with contextlib.suppress(OSError):
            row = snapshot(pid, glycin_pids)
            print(
                f"{row['time']:8s} {row['pid']:6d} {row['rss_mb']:6.1f}M "
                f"{row['anon_mb']:6.1f}M {row['file_mb']:6.1f}M {row['hwm_mb']:6.1f}M "
                f"{row['heap_mb']:5.1f}M {row['arenas']:2d}/{row['arenas_mb']:5.1f}M "
                f"{row['threads']:4d} {row['tokio']:4d} {row['glycin_mb']:6.1f}M"
            )
            if writer and csv_fh:
                writer.writerow(row)
                csv_fh.flush()


def sample_loop(
    limit: int,
    interval: float,
    writer: csv.DictWriter | None,
    csv_fh: TextIO | None,
    log_offset: int,
) -> None:
    iterator = range(1, limit + 1) if limit else iter(int, 1)
    for seen in iterator:
        print_sample(writer, csv_fh)
        log_offset, events = tail_log_events(log_offset)
        for ev in events:
            print(f"  LOG: {ev}")
        sys.stdout.flush()
        if limit and seen >= limit:
            break
        time.sleep(interval)


def main() -> int:
    args = parse_args()
    limit = 1 if args.once else args.count
    print(
        f"{'TIME':8s} {'PID':>6s} {'RSS':>7s} {'ANON':>7s} {'FILE':>7s} {'HWM':>7s} "
        f"{'HEAP':>6s} {'ARENAS':>11s} {'THR':>4s} {'TOK':>4s} {'GLYCIN':>7s}"
    )
    log_offset = LOG_PATH.stat().st_size if LOG_PATH.exists() else 0
    with contextlib.ExitStack() as stack:
        csv_fh = stack.enter_context(args.csv.open("w", newline="", encoding="utf-8")) if args.csv else None
        writer = csv.DictWriter(csv_fh, fieldnames=CSV_FIELDS) if csv_fh else None
        if writer:
            writer.writeheader()
        with contextlib.suppress(KeyboardInterrupt):
            sample_loop(limit, args.interval, writer, csv_fh, log_offset)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
