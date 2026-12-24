#!/usr/bin/env python3
"""Moves files to a real (temporary) Mac disk and back, then compares everything.

Usage: mac-roundtrip.py <tuck binary>
Runs once on APFS and once on exFAT, the format most new SSDs ship with.
"""
import hashlib, os, pty, shutil, subprocess, sys, tempfile, time, unicodedata
from pathlib import Path

TUCK = os.path.abspath(sys.argv[1])
TAG = "com.apple.metadata:_kMDItemUserTags"


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def make_files(root):
    (root / "many").mkdir(parents=True)
    (root / "empty folder").mkdir()
    for i in range(3000):
        (root / "many" / f"note {i}.txt").write_text(f"note {i}\n" * 20)
    with open(root / "big.bin", "wb") as f:
        for _ in range(300):
            f.write(os.urandom(1_000_000))
    (root / "caf\u00e9 \u4f60\u597d.txt").write_text("accents")
    (root / "Pap\u00e1" / "\u00c9t\u00e9").mkdir(parents=True)
    (root / "Pap\u00e1" / "\u00c9t\u00e9" / "r\u00e9sum\u00e9.txt").write_text("nested")
    (root / "zero").touch()
    script = root / "run.sh"
    script.write_text("#!/bin/sh\necho hi\n")
    script.chmod(0o755)
    (root / "link").symlink_to("big.bin")
    (root / "broken link").symlink_to("nowhere")
    run("xattr", "-w", TAG, "red", str(root / "zero"))
    os.utime(root / "big.bin", (1_600_000_000, 1_600_000_000))


def describe(root):
    out = {}
    for path in sorted(root.rglob("*")):
        name = unicodedata.normalize("NFC", str(path.relative_to(root)))
        if path.is_symlink():
            out[name] = ("link", os.readlink(path))
        elif path.is_dir():
            out[name] = ("folder",)
        else:
            st = path.stat()
            tag = subprocess.run(["xattr", "-p", TAG, str(path)], capture_output=True, text=True).stdout.strip() if name == "zero" else ""
            out[name] = ("file", hashlib.sha256(path.read_bytes()).hexdigest(), oct(st.st_mode & 0o777), int(st.st_mtime) // 2, tag)
    return out


def restore(path, drive):
    pid, fd = pty.fork()
    if pid == 0:
        os.execv(TUCK, [TUCK, "restore", str(path), "--drive", drive])
    os.write(fd, b"y")
    text = b""
    try:
        while chunk := os.read(fd, 4096):
            text += chunk
    except OSError:
        pass
    if os.waitpid(pid, 0)[1] != 0:
        sys.exit("restore failed:\n" + text.decode(errors="replace"))


failed = False
for fs in ("APFS", "ExFAT"):
    drive = f"TUCK{fs.upper()}"
    work = Path(tempfile.mkdtemp(prefix="tuck-test-", dir=Path.home()))
    image = work / "disk.dmg"
    run("hdiutil", "create", "-size", "1500m", "-fs", fs, "-volname", drive, str(image))
    run("hdiutil", "attach", str(image))
    try:
        folder = work / "My fil\u00e9s"
        make_files(folder)
        before = describe(folder)
        start = time.time()
        run("cp", "-Rp", str(folder), f"/Volumes/{drive}/plain")
        run("sync")
        copied = time.time() - start
        start = time.time()
        # On exFAT, rm itself can't delete some accented names, so don't insist.
        subprocess.run(["rm", "-rf", f"/Volumes/{drive}/plain"], capture_output=True)
        print(f"{fs}: plain cp {copied:.1f}s, plain rm {time.time() - start:.1f}s", flush=True)
        start = time.time()
        run(TUCK, "add", str(folder), "--drive", drive, "--no-confirm")
        moved = time.time() - start
        assert not folder.exists(), "the original should be gone after a move"
        start = time.time()
        restore(folder, drive)
        print(f"{fs}: moved in {moved:.1f}s, put back in {time.time() - start:.1f}s", flush=True)
        after = describe(folder)
        problems = [(n, before.get(n), after.get(n)) for n in sorted(before.keys() | after.keys()) if before.get(n) != after.get(n)]
        for p in problems[:10]:
            print("  DIFFERENT:", *p)
        print(f"  {len(before)} items, {len(problems)} different")
        failed |= bool(problems)
        left = [str(p) for p in Path(f"/Volumes/{drive}/Users").rglob("*") if not p.is_dir()]
        print(f"  {len(left)} files left behind on the drive", left[:5])
        failed |= bool(left)
    finally:
        subprocess.run(["hdiutil", "detach", f"/Volumes/{drive}", "-force"], capture_output=True)
        shutil.rmtree(work)
sys.exit(1 if failed else 0)
