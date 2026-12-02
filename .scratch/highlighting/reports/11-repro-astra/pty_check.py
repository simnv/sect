"""Check normal query completion on a disposable Unix PTY. Run from repo root."""

import fcntl
import os
from pathlib import Path
import select
import subprocess
import tempfile
import termios
import time


ROOT = Path(__file__).parent
DA1 = b"\x1b[c"
LIGHT = b"\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?1;2c"


def settings(path):
    fields = dict(part.split("=", 1) for part in path.read_text().strip().split(":")[1:])
    # Darwin sets PENDIN when canonical input resumes. It is kernel bookkeeping.
    flags = int(fields["lflag"], 16)
    fields["lflag"] = flags & ~getattr(termios, "PENDIN", 0)
    return fields


def inspect_case(name, chunks, *, missing=False, keyboard=False):
    master, slave = os.openpty()
    sample = ROOT / ("absent-file" if missing else "display.txt")
    args = ["target/release/sect", "--highlight", "always", "-f", "text",
            "--syntax", "text", "--exclude", "absent", str(sample)]
    if keyboard:
        args[-1:] = ["--until", "SECOND", "-"]

    def setup():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        os.tcsetpgrp(0, os.getpgrp())

    env = {"TERM": "xterm", "COLORFGBG": "15;0", "COLORTERM": "truecolor"}
    try:
        # A session leader that exits revokes its PTY on macOS. Compare the
        # modes inside the session while its shell still owns the terminal.
        with tempfile.TemporaryDirectory() as work:
            before, after = Path(work) / "before", Path(work) / "after"
            command = ['/bin/sh', '-c', '/bin/stty -g > "$1"; after=$2; shift 2; '
                       '"$@"; rc=$?; /bin/stty -g > "$after"; exit "$rc"',
                       'sh', str(before), str(after), *args]
            return exchange(name, chunks, missing, keyboard, master, slave, env,
                            setup, command, before, after)
    finally:
        os.close(slave)
        os.close(master)


def exchange(name, chunks, missing, keyboard, master, slave, env, setup, command,
             before, after):
    with subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave,
                          env=env, preexec_fn=setup) as child:
        try:
            captured = bytearray()
            sent = False
            start = time.monotonic()
            while True:
                assert time.monotonic() - start < 2, "query did not finish"
                if select.select([master], [], [], 0.005)[0]:
                    try:
                        data = os.read(master, 16384)
                    except OSError:
                        data = b""
                    if not data:
                        child.wait(timeout=1)
                        break
                    captured.extend(data)
                    if DA1 in captured and not sent:
                        for chunk in chunks:
                            os.write(master, chunk)
                            if len(chunks) > 1:
                                time.sleep(0.005)
                        if keyboard:
                            time.sleep(0.18)
                            os.write(master, b"SECOND\n")
                        sent = True
                elif child.poll() is not None:
                    break
            elapsed = (time.monotonic() - start) * 1000
            restored = settings(before) == settings(after)
            assert sent and restored, (name, sent, restored)
            assert child.returncode == (2 if missing else 0)
            print(f"{name:16} {elapsed:6.1f} ms  rc={child.returncode}  "
                  f"query={sent}  settings restored={restored}")
            return bytes(captured).partition(DA1)[2]
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()


if __name__ == "__main__":
    dark = inspect_case("silent", [])
    light = inspect_case("light", [LIGHT])
    assert dark != light
    split = inspect_case("split light", [LIGHT[:1], LIGHT[1:]])
    print("split light selected", "light" if split == light else
          "dark" if split == dark else "different output")
    inspect_case("partial", [b"\x1b]11;rgb:"])
    inspect_case("plain reply", [b"no response"])
    inspect_case("large reply", [b"x" * 2048])
    keyboard = inspect_case("typed input", [b"FIRST\n"], keyboard=True)
    print("first typed line present:", b"FIRST" in keyboard)
    assert b"SECOND" in keyboard
    inspect_case("error exit", [LIGHT], missing=True)
    master, slave = os.openpty()
    try:
        subprocess.run(["target/release/sect", "--highlight", "always", "--exclude",
                        "absent", ROOT / "display.txt"], stdin=slave, stdout=slave,
                       stderr=slave, start_new_session=True, env={"TERM": "xterm"},
                       timeout=2, check=True)
        capture = os.read(master, 2048)
        assert b"INFO" in capture and DA1 not in capture
        print("non-controlling PTY: no query")
    finally:
        os.close(slave)
        os.close(master)
