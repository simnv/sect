#!/usr/bin/env python3
"""M-4 reproducer: unbounded OSC 11 / DA1 reply read until timeout."""
import fcntl
import os
import pty
import select
import sys
import tempfile
import termios
import time

BIN = sys.argv[1] if len(sys.argv) > 1 else "./target/release/sect"
ENV = {"TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}

with tempfile.NamedTemporaryFile("wb", delete=False) as f:
    f.write(b"INFO 192.0.2.1 needle\n")
    infile = f.name

master, slave = pty.openpty()
flags = fcntl.fcntl(master, fcntl.F_GETFL)
fcntl.fcntl(master, fcntl.F_SETFL, flags | os.O_NONBLOCK)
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
tty_out = bytearray()
answered = False
streamed = 0
status = None
t0 = time.monotonic()
chunk_a = b"A" * 4096
while status is None and time.monotonic() - t0 < 2.0:
    r, w, _ = select.select([master], [master] if answered else [], [], 0.002)
    if master in r:
        try:
            c = os.read(master, 65536)
            tty_out.extend(c)
            if not answered and b"\x1b]11;?" in tty_out:
                answered = True
                # Start an OSC 11 reply with no BEL or ST terminator.
                streamed += os.write(master, b"\x1b]11;")
        except (BlockingIOError, OSError):
            pass
    if answered and master in w:
        try:
            streamed += os.write(master, chunk_a)
        except (BlockingIOError, OSError):
            pass
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st

elapsed = time.monotonic() - t0
os.close(master)
os.unlink(infile)
print(f"exit={os.waitstatus_to_exitcode(status)} elapsed={elapsed:.3f}s bytes_buffered_without_limit={streamed}")
