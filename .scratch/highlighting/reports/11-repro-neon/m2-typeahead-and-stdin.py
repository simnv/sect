#!/usr/bin/env python3
"""M-2 reproducer: OSC 11 query consumes user typeahead and interactive stdin."""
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

# Case 1: Typeahead before OSC 11 reply breaks light-theme detection and drops bytes.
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
os.write(master, b"typed_ahead")
time.sleep(0.01)
out = bytearray()
answered = False
status = None
t0 = time.monotonic()
while status is None and time.monotonic() - t0 < 2.0:
    r, _, _ = select.select([master], [], [], 0.01)
    if r:
        try:
            out.extend(os.read(master, 65536))
            if not answered and b"\x1b]11;?" in out:
                answered = True
                os.write(master, b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c")
        except OSError:
            pass
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st
os.close(master)
os.unlink(infile)
used_light = b"\x1b[38;2;0;113;151mINFO" in out
used_dark = b"\x1b[38;2;125;207;255mINFO" in out
print(f"Case 1 (typeahead + light reply): exit={os.waitstatus_to_exitcode(status)} light={used_light} dark={used_dark}")

# Case 2: Interactive stdin on a TTY loses the first line typed before query completes.
master, slave = pty.openpty()
pid = os.fork()
if pid == 0:
    os.close(master)
    os.setsid()
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
    os.dup2(slave, 0)
    os.dup2(slave, 1)
    os.dup2(slave, 2)
    os.close(slave)
    os.execve(BIN, [BIN, "needle"], ENV)

os.close(slave)
os.write(master, b"needle_from_user\n")
out = bytearray()
answered = False
sent_eof = False
status = None
t0 = time.monotonic()
while status is None and time.monotonic() - t0 < 2.0:
    r, _, _ = select.select([master], [], [], 0.01)
    if r:
        try:
            out.extend(os.read(master, 65536))
            if not answered and b"\x1b]11;?" in out:
                answered = True
                os.write(master, b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c")
        except OSError:
            pass
    if answered and not sent_eof and time.monotonic() - t0 > 0.15:
        sent_eof = True
        os.write(master, b"\x04\x04")
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st
if status is None:
    os.kill(pid, signal.SIGKILL)
    _, status = os.waitpid(pid, 0)
os.close(master)
print(f"Case 2 (stdin on TTY): exit={os.waitstatus_to_exitcode(status)} (1 = 'needle_from_user' was consumed and lost)")
