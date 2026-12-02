"""Check peak RSS for two highlight workloads on macOS and Linux."""

import os
from pathlib import Path
from statistics import median
import sys
from tempfile import TemporaryDirectory


def peak_rss(binary, flags, path, mode):
    argv = [binary, "--highlight", mode, *flags, str(path)]
    samples = []
    for _ in range(3):
        pid = os.posix_spawn(
            binary, argv, os.environ,
            file_actions=[(os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0)],
        )
        _, status, usage = os.wait4(pid, 0)
        if status != 0:
            raise SystemExit(f"sect exit code {os.waitstatus_to_exitcode(status)}")
        # macOS reports bytes. Linux reports KiB.
        samples.append(usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024))
    return median(samples)


def main(binary):
    with TemporaryDirectory() as tmp:
        path = Path(tmp)
        text = path / "dense.txt"
        text.write_bytes(b"a" * (1 << 20) + b"\n")
        doc = path / "string.json"
        doc.write_bytes(b'{"keep":"' + b"a" * (16 << 20) + b'"}\n')
        passed = True
        for path, flags in [
            (text, ["-f", "text", "--color", "always", "a"]),
            (doc, ["-f", "json", "-o", "json", "--compact", "-k", "keep"]),
        ]:
            plain = peak_rss(binary, flags, path, "never")
            themed = peak_rss(binary, flags, path, "always")
            ok = themed - plain <= 3 * (1 << 20)
            print(f"{path.name}: {plain} -> {themed} bytes, {'pass' if ok else 'fail'}")
            passed &= ok
        return 0 if passed else 1


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.platform not in ("darwin", "linux"):
        raise SystemExit("Run on macOS or Linux: python3 scripts/check-highlight-rss.py PATH_TO_SECT")
    sys.exit(main(str(Path(sys.argv[1]).resolve())))
