#!/usr/bin/env python3
"""M-1 reproducer: macOS F_GETPATH immutable-buffer UB in terminal-trx 0.2.6 and FD_SET panic on fd >= 1024."""
import fcntl
import os
import pty
import resource
import select
import sys
import tempfile
import termios
import time

ENV = {"TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}
TARGETS = [
    ("debug", "./target/debug/sect"),
    ("release", "./target/release/sect"),
]

with tempfile.NamedTemporaryFile("wb", delete=False) as f:
    f.write(b"INFO 192.0.2.1 needle\n")
    infile = f.name

for label, bin_path in TARGETS:
    if not os.path.exists(bin_path):
        print(f"{label}: binary not found ({bin_path})")
        continue
    for extra_fds in (0, 1030):
        master, slave = pty.openpty()
        orig = termios.tcgetattr(master)[3]
        tty_path = os.ttyname(slave)
        er, ew = os.pipe()
        pid = os.fork()
        if pid == 0:
            os.close(master)
            os.close(er)
            os.setsid()
            fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
            wo = os.open(tty_path, os.O_WRONLY)
            os.dup2(wo, 1)
            os.close(wo)
            os.dup2(ew, 2)
            os.close(ew)
            dn = os.open("/dev/null", os.O_RDONLY)
            os.dup2(dn, 0)
            os.close(dn)
            os.close(slave)
            if extra_fds > 0:
                soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
                resource.setrlimit(resource.RLIMIT_NOFILE, (min(2048, hard), hard))
                filler = os.open("/dev/null", os.O_RDONLY)
                os.set_inheritable(filler, True)
                while True:
                    fd2 = os.dup(filler)
                    os.set_inheritable(fd2, True)
                    if fd2 >= extra_fds:
                        break
            os.execve(bin_path, [bin_path, "needle", infile], ENV)
        os.close(slave)
        os.close(ew)
        tout, eout = bytearray(), bytearray()
        answered = False
        status = None
        t0 = time.monotonic()
        while status is None and time.monotonic() - t0 < 2.0:
            r, _, _ = select.select([master, er], [], [], 0.01)
            for fd in r:
                try:
                    c = os.read(fd, 65536)
                    if fd == master:
                        tout.extend(c)
                        if not answered and b"\x1b]11;?" in tout:
                            answered = True
                            os.write(master, b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?62;22c")
                    else:
                        eout.extend(c)
                except OSError:
                    pass
            done, st = os.waitpid(pid, os.WNOHANG)
            if done:
                status = st
        while True:
            r, _, _ = select.select([master, er], [], [], 0.02)
            if not r:
                break
            got = False
            for fd in r:
                try:
                    c = os.read(fd, 65536)
                    if c:
                        got = True
                        (tout if fd == master else eout).extend(c)
                except OSError:
                    pass
            if not got:
                break
        after = termios.tcgetattr(master)[3]
        raw_leaked = (after & (termios.ICANON | termios.ECHO)) != (orig & (termios.ICANON | termios.ECHO))
        first_err = eout.decode("utf-8", errors="replace").strip().splitlines()[:3]
        queried = b"\x1b]11;?" in tout
        print(
            f"{label:7s} extra_fds={extra_fds:4d}: exit={os.waitstatus_to_exitcode(status):3d} "
            f"queried={str(queried):5s} raw_leaked={str(raw_leaked):5s} "
            f"lflag={hex(orig)}->{hex(after)}"
        )
        if first_err:
            for line in first_err:
                print(f"  stderr: {line}")
        os.close(master)
        os.close(er)

os.unlink(infile)
