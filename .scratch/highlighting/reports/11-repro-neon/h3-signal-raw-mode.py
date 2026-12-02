#!/usr/bin/env python3
"""H-3 reproducer: terminal stays in raw mode (-icanon -echo) on SIGINT/SIGTERM during OSC 11 wait."""
import fcntl
import os
import pty
import select
import signal
import sys
import tempfile
import termios
import time

BIN = sys.argv[1] if len(sys.argv) > 1 else "./target/release/sect"
ENV = {"TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}

with tempfile.NamedTemporaryFile("wb", delete=False) as f:
    f.write(b"INFO 192.0.2.1 needle\n")
    infile = f.name

for sig_name, sig in [("SIGINT", signal.SIGINT), ("SIGTERM", signal.SIGTERM)]:
    master, slave = pty.openpty()
    orig = termios.tcgetattr(master)[3]
    pid = os.fork()
    if pid == 0:
        os.close(master)
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
        dn = os.open("/dev/null", os.O_RDONLY)
        os.dup2(dn, 0)
        os.close(dn)
        os.dup2(slave, 1)
        os.dup2(slave, 2)
        os.close(slave)
        os.execve(BIN, [BIN, "needle", infile], ENV)

    os.close(slave)
    out = bytearray()
    sent = False
    status = None
    t0 = time.monotonic()
    while status is None and time.monotonic() - t0 < 2.0:
        r, _, _ = select.select([master], [], [], 0.005)
        if r:
            try:
                out.extend(os.read(master, 65536))
                if not sent and b"\x1b]11;?" in out:
                    sent = True
                    time.sleep(0.01)
                    os.kill(pid, sig)
            except OSError:
                pass
        done, st = os.waitpid(pid, os.WNOHANG)
        if done:
            status = st
    after = termios.tcgetattr(master)[3]
    os.close(master)
    icanon_before = bool(orig & termios.ICANON)
    echo_before = bool(orig & termios.ECHO)
    icanon_after = bool(after & termios.ICANON)
    echo_after = bool(after & termios.ECHO)
    print(
        f"{sig_name}: exit={os.waitstatus_to_exitcode(status)} "
        f"lflag={hex(orig)}->{hex(after)} "
        f"ICANON:{icanon_before}->{icanon_after} ECHO:{echo_before}->{echo_after}"
    )

os.unlink(infile)
