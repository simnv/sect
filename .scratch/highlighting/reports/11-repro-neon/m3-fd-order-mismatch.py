#!/usr/bin/env python3
"""M-3 reproducer: foreground() checks stdout (PTY A), terminal-trx queries stderr (PTY B)."""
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

m_a, s_a = pty.openpty()
m_b, s_b = pty.openpty()
pid = os.fork()
if pid == 0:
    os.close(m_a)
    os.close(m_b)
    os.setsid()
    fcntl.ioctl(s_a, termios.TIOCSCTTY, 0)
    dn = os.open("/dev/null", os.O_RDONLY)
    os.dup2(dn, 0)
    os.close(dn)
    os.dup2(s_a, 1)
    os.close(s_a)
    os.dup2(s_b, 2)
    os.close(s_b)
    os.execve(BIN, [BIN, "needle", infile], ENV)

os.close(s_a)
os.close(s_b)
out_a, out_b = bytearray(), bytearray()
answered = False
status = None
t0 = time.monotonic()
while status is None and time.monotonic() - t0 < 2.0:
    r, _, _ = select.select([m_a, m_b], [], [], 0.01)
    for fd in r:
        try:
            c = os.read(fd, 65536)
            if fd == m_a:
                out_a.extend(c)
            else:
                out_b.extend(c)
                if not answered and b"\x1b]11;?" in out_b:
                    answered = True
                    os.write(m_b, b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c")
        except OSError:
            pass
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st

os.close(m_a)
os.close(m_b)
os.unlink(infile)
q_a = b"\x1b]11;?" in out_a
q_b = b"\x1b]11;?" in out_b
used_light_on_a = b"\x1b[38;2;0;113;151mINFO" in out_a
print(f"exit={os.waitstatus_to_exitcode(status)} PTY_A(stdout)_queried={q_a} PTY_B(stderr)_queried={q_b} PTY_A_used_light_from_B={used_light_on_a}")
print(f"PTY_B raw bytes: {bytes(out_b)!r}")
