#!/usr/bin/env python3
"""H-2 reproducer: UTF-8 char-boundary panic in xterm-color 1.0.2 on OSC 11 reply."""
import fcntl
import os
import pty
import select
import sys
import tempfile
import termios
import time

BIN = sys.argv[1] if len(sys.argv) > 1 else "./target/release/sect"
REPLY = b"\x1b]11;#\xe2\x82\xac\x07\x1b[?62;22c"  # '#' + 3-byte UTF-8 '€'
ENV = {"TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}

with tempfile.NamedTemporaryFile("wb", delete=False) as f:
    f.write(b"INFO 192.0.2.1 needle\n")
    infile = f.name

master, slave = pty.openpty()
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
answered = False
status = None
t0 = time.monotonic()
while status is None and time.monotonic() - t0 < 2.0:
    r, _, _ = select.select([master], [], [], 0.01)
    if r:
        try:
            chunk = os.read(master, 65536)
            out.extend(chunk)
            if not answered and b"\x1b]11;?" in out:
                answered = True
                os.write(master, REPLY)
        except OSError:
            pass
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st

while True:
    r, _, _ = select.select([master], [], [], 0.02)
    if not r:
        break
    try:
        chunk = os.read(master, 65536)
        if not chunk:
            break
        out.extend(chunk)
    except OSError:
        break

os.close(master)
os.unlink(infile)
print(f"reply_hex={REPLY.hex()}")
print(f"exit_status={os.waitstatus_to_exitcode(status)} (negative = signal number; -6 = SIGABRT)")
print("pty_output:")
print(out.decode("utf-8", errors="replace"))
