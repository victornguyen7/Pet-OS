"""Measures Pet Agent over a day (A-12): processor, memory, energy, battery and misses. macOS's own Python is enough.

    python3 tools/measure_day.py

It looks once a minute and ends by itself after 24 hours, or with Ctrl-C; then it prints the result against the limits in
docs/spec.md. It writes numbers only, into logs/ (not in git). Pet Agent's data is never opened: only when its file last
changed is looked at.
"""
import argparse
import csv
import ctypes
import datetime
import pathlib
import re
import subprocess
import time

lib = ctypes.CDLL(None)
quartz = ctypes.CDLL("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
quartz.CGEventSourceSecondsSinceLastEventType.restype = ctypes.c_double


class Usage(ctypes.Structure):
    """struct rusage_info_v6 in sys/resource.h, as far as it is used here"""
    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [(name, ctypes.c_uint64) for name in (
        "user system idle_wakeups wakeups pageins wired resident footprint start exit child_user child_system child_idle_wakeups "
        "child_wakeups child_pageins child_elapsed read written q1 q2 q3 q4 q5 q6 q7 billed_system serviced_system logical_writes "
        "max_footprint instructions cycles billed_energy serviced_energy interval_footprint runnable flags user_p system_p "
        "instructions_p cycles_p energy energy_p secure_time secure_time_p neural neural_max").split()] + [("rest", ctypes.c_uint64 * 32)]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


base = Timebase()
lib.mach_timebase_info(ctypes.byref(base))


def processes(program):
    """{pid: usage} of the app and of the WebKit helpers that macOS keeps for it"""
    listed = [line.split(None, 1) for line in subprocess.run(["ps", "-axo", "pid=,comm="], capture_output=True, text=True).stdout.splitlines()]
    app = {int(pid) for pid, name in listed if name.startswith(program)}
    helpers = {int(pid) for pid, name in listed if "com.apple.WebKit" in name and lib.responsibility_get_pid_responsible_for_pid(int(pid)) in app}
    found = {}
    for pid in app | helpers:
        usage = Usage()
        if lib.proc_pid_rusage(pid, 6, ctypes.byref(usage)) == 0:
            found[pid, usage.start] = usage
    return found


def seconds(usage):
    # children that have ended, such as the task fetcher, are in the app's own numbers
    return (usage.user + usage.system + usage.child_user + usage.child_system) * base.numer / base.denom / 1e9


def battery():
    text = subprocess.run(["pmset", "-g", "batt"], capture_output=True, text=True).stdout
    percent = re.search(r"(\d+)%", text)
    return int(percent[1]) if percent else None, "'Battery Power'" in text


def nothing_to_note(program):
    """Whether the app's own window, or the lock screen, is in front: it notes nothing about either"""
    ask = lambda *what: subprocess.run(["lsappinfo", *what], capture_output=True, text=True).stdout.strip()
    front = ask("info", "-only", "bundlepath", ask("front"))
    return f'"{program.rstrip("/")}"' in front or "/loginwindow.app" in front


def measure(program, data, end, every, rows, out):
    """One row a minute, until `end`. A sleep of the Mac is no time: the monotonic clock stands still meanwhile."""
    before, clock, wall = processes(program), time.monotonic(), time.time()
    seen = set(before)  # when the app was last there
    while time.time() < end:
        time.sleep(every)
        now, passed = processes(program), time.monotonic() - clock
        clock += passed
        asleep, wall = time.time() - wall - passed, time.time()
        level, unplugged = battery()
        active = quartz.CGEventSourceSecondsSinceLastEventType(0, ctypes.c_uint32(0xFFFFFFFF)) < every
        try:
            quiet = time.time() - data.stat().st_mtime
        except OSError:
            quiet = None
        row = {
            "time": datetime.datetime.now().isoformat(timespec="seconds"),
            "seconds": round(passed, 1),
            "processes": len(now),
            "cpu_seconds": round(sum(seconds(u) - (seconds(before[key]) if key in before else 0) for key, u in now.items()), 3),
            "memory_mb": round(sum(u.footprint for u in now.values()) / 1e6, 1),
            "energy_joule": round(sum(u.energy - (before[key].energy if key in before else 0) for key, u in now.items()) / 1e9, 3),
            # there again, as another process; one that only ends is "Not running"
            "restarted": int(bool(now and seen) and not seen & set(now)),
            "active": int(active),
            # someone is at the Mac and the app runs, but has noted nothing for a minute. Not right after a sleep
            "missed": int(bool(now) and active and asleep < 5 and (quiet is None or quiet > 60) and not nothing_to_note(program)),
            "battery": level,
            "unplugged": int(unplugged),
        }
        before, seen = now, set(now) or seen
        rows.append(row)
        out(row)


def average(rows, what, per=None):
    return sum(r[what] for r in rows) / (sum(r[per] for r in rows) if per else len(rows))


def report(rows):
    on = [r for r in rows if r["processes"]]
    if not on:
        return "Pet Agent did not run."
    hours = sum(r["seconds"] for r in rows) / 3600
    active = [r for r in on if r["active"]]
    cpu = 100 * average(active or on, "cpu_seconds", "seconds")
    top = max(r["memory_mb"] for r in on)
    part = max(1, min(60, len(on) // 2))
    first, last = average(on[:part], "memory_mb"), average(on[-part:], "memory_mb")
    drain = [a["battery"] - b["battery"] for a, b in zip(rows, rows[1:]) if a["unplugged"] and b["unplugged"] and a["battery"] is not None and b["battery"] is not None]
    passed = lambda ok: "ok" if ok else "TOO MUCH"
    return "\n".join([
        f"Measured {hours:.1f} hours with the Mac awake, {len(active)} looks with someone at it.",
        f"Processor: {cpu:.2f}% on average while someone was at the Mac (limit 5%): {passed(cpu < 5)}",
        f"Memory: {top:.0f} MB at most (limit 300 MB): {passed(top < 300)}. {first:.0f} MB at the start, {last:.0f} MB at the end.",
        f"Energy: {sum(r['energy_joule'] for r in on) / 3600:.2f} Wh. A MacBook's battery holds 50 to 100 Wh.",
        f"Battery, used by the whole Mac while unplugged: {sum(drain)}% in {len(drain)} looks.",
        f"Missed: {sum(r['missed'] for r in rows)} looks with someone at the Mac and nothing noted. This includes the time in which you told the pet to look away.",
        f"Not running: {len(rows) - len(on)} looks. Started again: {sum(r['restarted'] for r in rows)} times, after a crash or because you quit and opened it.",
    ])


def main():
    parser = argparse.ArgumentParser(description="Measures Pet Agent over a day (A-12). Ctrl-C ends it early.")
    parser.add_argument("--app", default="/Applications/Pet Agent.app")
    parser.add_argument("--data", default="~/Library/Application Support/com.hiennguyen.petagent/pet.db", help="only its last change is looked at")
    parser.add_argument("--hours", type=float, default=24)
    parser.add_argument("--every", type=float, default=60, help="seconds between two looks")
    options = parser.parse_args()
    logs = pathlib.Path(__file__).parent.parent / "logs"
    logs.mkdir(exist_ok=True)
    path = logs / f"day-{datetime.datetime.now():%Y-%m-%d-%H%M%S}.csv"
    rows = []
    with path.open("w", newline="") as file:
        def out(row):
            writer = csv.DictWriter(file, row)
            if len(rows) == 1:
                writer.writeheader()
            writer.writerow(row)
            file.flush()
        print(f"Measuring for {options.hours:g} hours. Ctrl-C ends it and shows the result. Leave this window open.")
        try:
            measure(options.app.rstrip("/") + "/", pathlib.Path(options.data).expanduser(), time.time() + options.hours * 3600, options.every, rows, out)
        except KeyboardInterrupt:
            print()
    print(report(rows) if rows else "Nothing was measured yet.")
    print(f"Every look: {path}")


if __name__ == "__main__":
    main()
