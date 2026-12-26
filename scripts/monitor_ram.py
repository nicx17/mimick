#!/usr/bin/env python3
"""Monitor live RAM, threads, glibc arenas, and cache events for the installed Mimick Flatpak."""

import argparse
import csv
import datetime
import os
import sys
import time
from pathlib import Path

LOG_PATH = Path.home() / ".var/app/dev.nicx.mimick/cache/mimick/mimick_rCURRENT.log"
INTERESTING = (
    "Library window closing",
    "LibraryWindowUi dropped",
    "Thumbnail cache",
    "ThumbnailCache memory budget",
)


def find_mimick_pids() -> tuple[list[int], list[int]]:
    """Return (mimick_pids, glycin_pids) from /proc."""
    mimick, glycin = [], []
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        pid = int(entry)
        try:
            comm = Path(f"/proc/{pid}/comm").read_text().strip()
            cmdline = Path(f"/proc/{pid}/cmdline").read_bytes().decode(errors="replace")
        except OSError:
            continue
        if comm == "mimick":
            mimick.append(pid)
        elif "glycin-image-rs" in cmdline:
            glycin.append(pid)
    return sorted(mimick), sorted(glycin)


def read_status_kb(pid: int) -> dict[str, int]:
    """Read key memory and thread fields from /proc/<pid>/status."""
    want = ("VmRSS", "RssAnon", "RssFile", "RssShmem", "VmHWM", "VmSize", "Threads")
    out: dict[str, int] = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        key, _, rest = line.partition(":")
        if key in want:
            out[key] = int(rest.strip().split()[0])
    return out


def count_tokio_threads(pid: int) -> int:
    """Count threads named tokio-rt-worker inside pid."""
    count = 0
    for tid in os.listdir(f"/proc/{pid}/task"):
        try:
            if Path(f"/proc/{pid}/task/{tid}/comm").read_text().strip() == "tokio-rt-worker":
                count += 1
        except OSError:
            continue
    return count


def classify_smaps_header(line: str) -> str:
    parts = line.split(None, 5)
    name = parts[5].strip() if len(parts) > 5 else "[anon]"
    if name.startswith("[heap]"):
        return "heap"
    if parts[1].startswith("rw") and not name.startswith("/"):
        return "anon"
    return ""


def is_smaps_header(line: str) -> bool:
    toks = line.split()
    return bool(toks and "-" in toks[0] and len(toks) >= 5 and ":" not in toks[0])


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
    for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
        if is_smaps_header(line):
            heap_kb = record_region(kind, cur_rss, arenas_kb, heap_kb)
            kind = classify_smaps_header(line)
            cur_rss = 0
        elif kind and line.startswith("Rss:"):
            cur_rss = int(line.split()[1])
    heap_kb = record_region(kind, cur_rss, arenas_kb, heap_kb)
    return len(arenas_kb), sum(arenas_kb) / 1024.0, heap_kb / 1024.0


def sum_rss_mb(pids: list[int]) -> float:
    total_kb = 0
    for pid in pids:
        try:
            total_kb += read_status_kb(pid).get("VmRSS", 0)
        except OSError:
            continue
    return total_kb / 1024.0


def tail_log_events(offset: int) -> tuple[int, list[str]]:
    """Read any new lifecycle/cache lines from the Flatpak log file."""
    if not LOG_PATH.exists():
        return offset, []
    size = LOG_PATH.stat().st_size
    if size < offset:
        offset = 0
    events: list[str] = []
    with LOG_PATH.open("r", encoding="utf-8", errors="replace") as fh:
        fh.seek(offset)
        for line in fh:
            if any(tag in line for tag in INTERESTING):
                events.append(line.strip())
        return fh.tell(), events


def snapshot(pid: int, glycin_pids: list[int]) -> dict[str, object]:
    st = read_status_kb(pid)
    tokio = count_tokio_threads(pid)
    arena_cnt, arena_mb, heap_mb = measure_anon_arenas(pid)
    return {
        "time": datetime.datetime.now().strftime("%H:%M:%S"),
        "pid": pid,
        "rss_mb": round(st.get("VmRSS", 0) / 1024.0, 1),
        "anon_mb": round(st.get("RssAnon", 0) / 1024.0, 1),
        "file_mb": round(st.get("RssFile", 0) / 1024.0, 1),
        "hwm_mb": round(st.get("VmHWM", 0) / 1024.0, 1),
        "heap_mb": round(heap_mb, 1),
        "arenas": arena_cnt,
        "arenas_mb": round(arena_mb, 1),
        "threads": st.get("Threads", 0),
        "tokio": tokio,
        "glycin_mb": round(sum_rss_mb(glycin_pids), 1),
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--interval", type=float, default=2.0, help="Seconds between samples")
    parser.add_argument("--count", type=int, default=0, help="Stop after N samples (0 = forever)")
    parser.add_argument("--once", action="store_true", help="Print one sample and exit")
    parser.add_argument("--csv", type=Path, help="Optional CSV output path")
    return parser.parse_args()


CSV_FIELDS = [
    "time", "pid", "rss_mb", "anon_mb", "file_mb", "hwm_mb",
    "heap_mb", "arenas", "arenas_mb", "threads", "tokio", "glycin_mb",
]


def print_sample(writer: csv.DictWriter | None, csv_fh: object) -> None:
    mimick_pids, glycin_pids = find_mimick_pids()
    if not mimick_pids:
        print(f"{datetime.datetime.now():%H:%M:%S}  waiting for mimick Flatpak process...")
        return
    for pid in mimick_pids:
        try:
            row = snapshot(pid, glycin_pids)
        except OSError:
            continue
        print(
            f"{row['time']:8s} {row['pid']:6d} {row['rss_mb']:6.1f}M "
            f"{row['anon_mb']:6.1f}M {row['file_mb']:6.1f}M {row['hwm_mb']:6.1f}M "
            f"{row['heap_mb']:5.1f}M {row['arenas']:2d}/{row['arenas_mb']:5.1f}M "
            f"{row['threads']:4d} {row['tokio']:4d} {row['glycin_mb']:6.1f}M"
        )
        if writer and csv_fh:
            writer.writerow(row)
            csv_fh.flush()


def open_csv(path: Path | None) -> tuple[object, csv.DictWriter | None]:
    if not path:
        return None, None
    fh = path.open("w", newline="", encoding="utf-8")
    writer = csv.DictWriter(fh, fieldnames=CSV_FIELDS)
    writer.writeheader()
    return fh, writer


def main() -> int:
    args = parse_args()
    limit = 1 if args.once else args.count
    print(
        f"{'TIME':8s} {'PID':>6s} {'RSS':>7s} {'ANON':>7s} {'FILE':>7s} {'HWM':>7s} "
        f"{'HEAP':>6s} {'ARENAS':>11s} {'THR':>4s} {'TOK':>4s} {'GLYCIN':>7s}"
    )
    csv_fh, writer = open_csv(args.csv)
    log_offset = LOG_PATH.stat().st_size if LOG_PATH.exists() else 0
    seen = 0
    try:
        while True:
            print_sample(writer, csv_fh)
            log_offset, events = tail_log_events(log_offset)
            for ev in events:
                print(f"  LOG: {ev}")
            sys.stdout.flush()
            seen += 1
            if limit and seen >= limit:
                return 0
            time.sleep(args.interval)
    except KeyboardInterrupt:
        return 0
    finally:
        if csv_fh:
            csv_fh.close()


if __name__ == "__main__":
    raise SystemExit(main())
