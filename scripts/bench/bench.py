#!/usr/bin/env python3
"""SENTRI performance harness (Linux; Python standard library only).

Runs a SENTRI binary against an isolated environment (its own HOME, config
and database) and reports:

* CLI timings (`status`, `feed`, `search`), repeated like hyperfine.
* TUI timings in a pseudo-terminal that answers terminal queries the way a
  graphics-capable terminal does: first frame, feed and overview load,
  idle CPU and redraws, key latency while navigating, switching views and
  searching, and resident memory.

Usage:
    scripts/bench/bench.py --bin target/release/sentri --db path/to.db [--json out.json]

Seed databases with:
    cargo run --release -p sentri-storage --example perf_seed -- <db> <count>

Nothing here touches the real configuration or database: everything runs in
a temporary HOME. No network access is needed (collection and GitHub are
disabled in the generated configuration).
"""

import argparse
import json
import os
import pty
import re
import select
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

CLK_TCK = os.sysconf("SC_CLK_TCK")


def make_env(tmp, db, animation):
    home = os.path.join(tmp, "home")
    cfg_dir = os.path.join(home, ".config", "sentri")
    os.makedirs(cfg_dir, exist_ok=True)
    data = os.path.join(home, ".local", "share", "sentri")
    os.makedirs(data, exist_ok=True)
    db_copy = os.path.join(data, "sentri.db")
    shutil.copy(db, db_copy)
    for side in ("-wal", "-shm"):
        if os.path.exists(db + side):
            shutil.copy(db + side, db_copy + side)
    config = os.path.join(cfg_dir, "config.toml")
    env = {
        "HOME": home,
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "TERM": "xterm-kitty",
        "LANG": "en_US.UTF-8",
        "XDG_CONFIG_HOME": os.path.join(home, ".config"),
        "XDG_DATA_HOME": os.path.join(home, ".local", "share"),
        "XDG_CACHE_HOME": os.path.join(home, ".cache"),
        "SENTRI_LOG": "warn,sentri::perf=trace",
    }
    return env, config, db_copy, data, animation


def write_config(binary, env, config, db_copy, animation):
    subprocess.run([binary, "--config", config, "config", "init"], env=env,
                   check=True, capture_output=True)
    text = open(config).read()
    text = text.replace('# database = "/custom/path/sentri.db"',
                        f'database = "{db_copy}"', 1)
    text = re.sub(r"(?m)^completed = .*$", "completed = true", text)
    text = re.sub(r"(?m)^startup_animation = .*$",
                  f"startup_animation = {'true' if animation else 'false'}", text)
    text = re.sub(r'(?m)^collect_on_start = .*$', 'collect_on_start = "never"', text)
    text = re.sub(r'(?m)^username = .*$', '# username = ""', text)
    open(config, "w").write(text)


def bench_cli(binary, env, config, args, runs):
    times = []
    for i in range(runs + 2):
        t = time.perf_counter()
        subprocess.run([binary, "--config", config, *args], env=env, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if i >= 2:  # two warm-up runs
            times.append((time.perf_counter() - t) * 1000)
    return {
        "mean_ms": round(statistics.mean(times), 1),
        "min_ms": round(min(times), 1),
        "stdev_ms": round(statistics.stdev(times), 1) if len(times) > 1 else 0.0,
    }


# Replies a graphics-capable terminal (kitty-like) gives to the queries SENTRI
# and its libraries send at startup.
REPLIES = [
    (b"\x1b_Gi=", b"\x1b_Gi=31;OK\x1b\\"),
    (b"\x1b[16t", b"\x1b[6;20;10t"),
    (b"\x1b[c", b"\x1b[?62;4;22c"),
    (b"\x1b[6n", b"\x1b[1;1R"),
    (b"\x1b[5n", b"\x1b[0n"),
]


class Tui:
    def __init__(self, binary, env, config, cols=200, rows=55):
        self.t0 = time.time()
        pid, fd = pty.fork()
        if pid == 0:
            os.execve(binary, [binary, "--config", config], env)
        self.pid, self.fd = pid, fd
        import fcntl
        import struct
        import termios
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.out = bytearray()
        self.bytes = 0
        self.first_byte = None

    def pump(self, seconds):
        """Reads output for `seconds`, answering terminal queries."""
        end = time.time() + seconds
        got = 0
        while True:
            left = end - time.time()
            if left <= 0:
                break
            r, _, _ = select.select([self.fd], [], [], left)
            if not r:
                continue
            try:
                chunk = os.read(self.fd, 65536)
            except OSError:
                break
            if not chunk:
                break
            if self.first_byte is None:
                self.first_byte = time.time() - self.t0
            got += len(chunk)
            self.bytes += len(chunk)
            for query, reply in REPLIES:
                if query in chunk:
                    os.write(self.fd, reply)
        return got

    def key_latency(self, key, wait=0.25):
        """Sends `key` and returns ms until the first byte of the redraw."""
        os.write(self.fd, key)
        t = time.time()
        r, _, _ = select.select([self.fd], [], [], 2.0)
        lat = (time.time() - t) * 1000 if r else None
        self.pump(wait)
        return lat

    def cpu_ticks(self):
        fields = open(f"/proc/{self.pid}/stat").read().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])

    def mem(self):
        status = open(f"/proc/{self.pid}/status").read()
        get = lambda k: int(re.search(rf"{k}:\s+(\d+) kB", status).group(1)) // 1024
        return {"rss_mib": get("VmRSS"), "hwm_mib": get("VmHWM")}

    def threads(self):
        return len(os.listdir(f"/proc/{self.pid}/task"))

    def quit(self):
        try:
            os.write(self.fd, b"q")
            self.pump(0.5)
            os.kill(self.pid, signal.SIGTERM)
        except OSError:
            pass
        os.waitpid(self.pid, 0)


def perf_events(log_path, t0):
    """(seconds since spawn, message, fields) of each sentri::perf log line."""
    events = []
    if not os.path.exists(log_path):
        return events
    for line in open(log_path, errors="replace"):
        if "sentri::perf" not in line:
            continue
        m = re.match(r"(\S+)Z", line)
        if not m:
            continue
        stamp = m.group(1)
        base, frac = (stamp.split(".") + ["0"])[:2]
        ts = time.mktime(time.strptime(base, "%Y-%m-%dT%H:%M:%S")) - time.timezone
        ts += float("0." + frac)
        fields = dict(re.findall(r"(\w+)=(\d+)", line))
        msg = line.split("sentri::perf:", 1)[1].strip()
        events.append((ts - t0, msg, fields))
    return events


def bench_tui(binary, env, config, data_dir, quick=False):
    log = os.path.join(data_dir, "sentri.log")
    if os.path.exists(log):
        os.remove(log)
    tui = Tui(binary, env, config)
    # Startup: let it settle.
    tui.pump(3.0)
    events = perf_events(log, tui.t0)
    first = next((t for t, m, _ in events if m.startswith("first frame")), None)
    feed = next(((t, f) for t, m, f in events if "feed loaded" in m), (None, {}))
    overview = next(((t, f) for t, m, f in events if "overview loaded" in m), (None, {}))
    ready = None
    if feed[0] is not None and overview[0] is not None:
        after = max(feed[0], overview[0])
        ready = next((t for t, m, _ in events if " draw" in " " + m and t >= after), None)
    startup_mem = tui.mem()
    # Idle: no input for a while.
    idle_s = 5 if quick else 10
    c0, b0 = tui.cpu_ticks(), tui.bytes
    tui.pump(idle_s)
    idle_cpu = (tui.cpu_ticks() - c0) / CLK_TCK / idle_s * 100
    idle_bytes = tui.bytes - b0
    # Navigation: move through the feed of a section.
    tui.key_latency(b"2", 1.5)  # the first feed section
    c0 = tui.cpu_ticks()
    nav = [tui.key_latency(b"j", 0.08) for _ in range(40)]
    nav_cpu = (tui.cpu_ticks() - c0) / CLK_TCK
    # View switching (each switch reloads the feed).
    c0 = tui.cpu_ticks()
    t_sw = time.time()
    switch = [tui.key_latency(bytes([k]), 0.6) for k in b"3456712"]
    switch_cpu = (tui.cpu_ticks() - c0) / CLK_TCK
    switch_events = [e for e in perf_events(log, tui.t0) if e[0] >= t_sw - tui.t0]
    switch_feed_ms = [int(f["ms"]) for _, m, f in switch_events if "feed loaded" in m]
    switch_over_ms = [int(f["ms"]) for _, m, f in switch_events if "overview loaded" in m]
    # Search: type a word and submit.
    c0 = tui.cpu_ticks()
    tui.key_latency(b"/", 0.2)
    typing = [tui.key_latency(bytes([c]), 0.05) for c in b"rust"]
    t_search = time.time()
    tui.key_latency(b"\r", 1.5)
    search_events = [e for e in perf_events(log, tui.t0) if e[0] >= t_search - tui.t0]
    search_ms = [int(f["ms"]) for _, m, f in search_events if "feed loaded" in m]
    search_cpu = (tui.cpu_ticks() - c0) / CLK_TCK
    end_mem = tui.mem()
    threads = tui.threads()
    draws = [int(f["us"]) for _, m, f in perf_events(log, tui.t0) if m.startswith("draw")]
    tui.quit()

    def ms(v):
        return None if v is None else round(v * 1000)

    def stats(values):
        values = [v for v in values if v is not None]
        if not values:
            return None
        values.sort()
        return {
            "median": round(statistics.median(values), 1),
            "p95": round(values[min(len(values) - 1, int(len(values) * 0.95))], 1),
            "max": round(max(values), 1),
        }

    return {
        "first_byte_ms": ms(tui.first_byte),
        "first_frame_ms": ms(first),
        "feed_loaded_ms": ms(feed[0]),
        "feed_query_ms": int(feed[1].get("ms", -1)) if feed[1] else None,
        "overview_loaded_ms": ms(overview[0]),
        "overview_query_ms": int(overview[1].get("ms", -1)) if overview[1] else None,
        "ready_ms": ms(ready),
        "startup_rss_mib": startup_mem["rss_mib"],
        "idle_cpu_pct": round(idle_cpu, 2),
        "idle_bytes_written": idle_bytes,
        "nav_key_latency_ms": stats(nav),
        "nav_cpu_s": round(nav_cpu, 2),
        "switch_key_latency_ms": stats(switch),
        "switch_feed_query_ms": stats(switch_feed_ms),
        "switch_overview_query_ms": stats(switch_over_ms),
        "switch_cpu_s": round(switch_cpu, 2),
        "search_typing_latency_ms": stats(typing),
        "search_query_ms": stats(search_ms),
        "search_cpu_s": round(search_cpu, 2),
        "draw_us": stats(draws),
        "frames": len(draws),
        "end_rss_mib": end_mem["rss_mib"],
        "peak_rss_mib": end_mem["hwm_mib"],
        "threads": threads,
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bin", required=True)
    ap.add_argument("--db", required=True, action="append",
                    help="database to test (repeat for several)")
    ap.add_argument("--runs", type=int, default=10)
    ap.add_argument("--animation", action="store_true",
                    help="keep the startup animation on")
    ap.add_argument("--no-tui", action="store_true")
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--json")
    a = ap.parse_args()
    binary = os.path.abspath(a.bin)
    results = {}
    for db in a.db:
        with tempfile.TemporaryDirectory(prefix="sentri-bench-") as tmp:
            env, config, db_copy, data, anim = make_env(tmp, db, a.animation)
            write_config(binary, env, config, db_copy, anim)
            r = {}
            for name, args in [
                ("cli_status", ["status"]),
                ("cli_feed", ["feed"]),
                ("cli_feed_news", ["news"]),
                ("cli_search", ["search", "rust"]),
            ]:
                r[name] = bench_cli(binary, env, config, args, a.runs)
            if not a.no_tui:
                r["tui"] = bench_tui(binary, env, config, data, a.quick)
            results[os.path.basename(db)] = r
            print(os.path.basename(db), json.dumps(r, indent=1), file=sys.stderr)
    if a.json:
        json.dump(results, open(a.json, "w"), indent=1)


if __name__ == "__main__":
    main()
