#!/usr/bin/env python3
"""Starts the SENTRI interface in a real pseudo-terminal, moves around and
quits, checking that it draws, reads keys and gives the terminal back.

Usage: scripts/smoke-tui.py <path to sentri> [work dir]

Linux and macOS (Python's pty module). Uses a throwaway configuration and
never touches the real one.
"""

import os
import pty
import select
import struct
import sys
import tempfile
import time

try:
    import fcntl
    import termios
except ImportError:  # pragma: no cover
    sys.exit("smoke-tui.py needs a Unix pseudo-terminal")


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    binary = os.path.abspath(sys.argv[1])
    work = sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp(prefix="sentri-tui-")
    os.makedirs(work, exist_ok=True)
    config = os.path.join(work, "config.toml")
    with open(config, "w", encoding="utf-8") as f:
        f.write(f'[storage]\ndatabase = "{work}/sentri.db"\n\n[ui]\nimages = "halfblock"\n')

    pid, fd = pty.fork()
    if pid == 0:
        env = dict(os.environ, TERM="xterm-256color", COLORTERM="truecolor", LANG="C.UTF-8")
        os.execve(binary, [binary, "--config", config], env)

    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
    output = bytearray()

    def pump(seconds: float) -> None:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            ready, _, _ = select.select([fd], [], [], 0.1)
            if ready:
                try:
                    chunk = os.read(fd, 65536)
                except OSError:
                    return
                if not chunk:
                    return
                output.extend(chunk)

    pump(4)
    # Move down and up, open and close help, then quit.
    for key, wait in ((b"j", 0.5), (b"k", 0.5), (b"?", 1.0), (b"\x1b", 1.0), (b"q", 2.0)):
        os.write(fd, key)
        pump(wait)

    status = None
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        done, raw = os.waitpid(pid, os.WNOHANG)
        if done:
            status = os.waitstatus_to_exitcode(raw)
            break
        pump(0.2)
    if status is None:
        os.kill(pid, 9)
        print("x the interface did not quit on 'q'")
        return 1

    text = output.decode("utf-8", "replace")
    checks = {
        "exit code 0": status == 0,
        "entered the alternate screen": "\x1b[?1049h" in text,
        "left the alternate screen": "\x1b[?1049l" in text,
        "cursor shown again": "\x1b[?25h" in text,
        "drew the SENTRI header": "SENTRI" in text,
        "created the database": os.path.exists(os.path.join(work, "sentri.db")),
    }
    failed = [name for name, ok in checks.items() if not ok]
    for name, ok in checks.items():
        print(("  ok " if ok else "  x ") + name)
    if failed:
        tail = text[-2000:].encode("unicode_escape").decode()
        print(f"\nlast output:\n{tail}")
        return 1
    print("interface smoke test passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
