"""Serial macOS reader-long driver. Run from the fixture's build tree."""
import argparse
import ctypes
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import threading
import time
from trace_ledger import replay

PDF = "0cd6bbda70a30226fdbb32e521b465c1ac91b8dda070701e29e22d0bdedd38c8"
PLAN = [f"9-{kind}-{mode}-{i}" for kind in ("obs", "raw", "wheel")
        for mode in ("hide", "visible") for i in range(1, 2 if kind == "wheel" else 4)]


def now():
    return datetime.datetime.now().astimezone().isoformat(timespec="milliseconds")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def save(path, **record):
    with path.open("a") as f:
        print(json.dumps(dict(time=now(), **record)), file=f)


def command(*args):
    return subprocess.check_output(args, text=True, timeout=4)


def desktop(out, own=None):
    # Only session state, idle duration and conflicting process names. No event tap.
    info = json.loads(command("osascript", "-l", "JavaScript", "-e", """
        ObjC.import("AppKit"); ObjC.import("CoreGraphics");
        const s = ObjC.deepUnwrap(ObjC.castRefToObject($.CGSessionCopyCurrentDictionary()));
        JSON.stringify({console:s.kCGSSessionOnConsoleKey, login:s.kCGSessionLoginDoneKey,
          locked:s.CGSSessionScreenIsLocked ?? false, dpr:$.NSScreen.mainScreen.backingScaleFactor,
          reduced:$.NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion,
          asleep:$.CGDisplayIsAsleep($.CGMainDisplayID())})"""))
    idle = command("ioreg", "-c", "IOHIDSystem", "-r", "-d", "1")
    info["idle"] = int(re.search(r'"HIDIdleTime" = (\d+)', idle)[1]) / 1e9
    conflicts = []
    for line in command("ps", "-axo", "pid=,ppid=,comm=").splitlines():
        pid, ppid, path = line.split(None, 2)
        if own is not None and own in (pid, ppid):
            continue
        if Path(path).name.lower() in {"pdfx", "pdfx-pdf-worker", "screencapture", "screenrecord", "pensieve"}:
            conflicts.append(pid)
    save(out / "desktop.jsonl", **info, own=own, conflicts=conflicts)
    if (not info["console"] or not info["login"] or info["locked"] or info["asleep"]
            or info["dpr"] != 2 or info["reduced"] or info["idle"] < 5 or conflicts):
        raise RuntimeError(f"desktop unavailable: {info}, conflicts={conflicts}")


def identity(out, name, parent, exe, hashes):
    # Only sample after the first page has rendered. The worker may start lazily.
    lib = ctypes.CDLL("/usr/lib/libproc.dylib")
    matches = []
    for line in command("ps", "-axo", "pid=,ppid=,comm=").splitlines():
        pid, ppid, path = line.split(None, 2)
        if parent not in (pid, ppid):
            continue
        want = exe if pid == parent else exe.with_name("pdfx-pdf-worker")
        buf = ctypes.create_string_buffer(4096)
        size = lib.proc_pidpath(int(pid), buf, len(buf))
        actual = os.fsdecode(buf.value) if size > 0 else None
        if actual == path == str(want):
            digest = sha(want)
            matches.append(dict(pid=pid, ppid=ppid, path=actual, sha256=digest, ok=digest == hashes[want]))
    save(out / "identity.jsonl", name=name, paths=matches)
    if (len(matches) != 2 or not all(m["ok"] for m in matches)
            or sum(m["ppid"] == parent for m in matches) != 1):
        raise RuntimeError("unconfirmed worker identity")


def run(out, name, exe, hashes, deadline):
    _, kind, mode, _ = name.split("-")
    desktop(out)
    if time.time() > deadline - 35:
        raise RuntimeError("insufficient time to start another process")
    env = dict(os.environ, PDFX_SMOKE_FIXTURE="long-" + mode)
    env.pop("PDFX_READER_TRACE", None)
    if kind != "raw":
        env["PDFX_READER_TRACE"] = "wheel" if kind == "wheel" else "observe"
    if sha(Path("target/reader-long.pdf")) != PDF:
        raise RuntimeError("unexpected fixture")
    start = now()
    stop, errors = threading.Event(), []
    with ((out / (name + ".log")).open("xb", buffering=0) as log,
          (out / (name + ".recv")).open("x", buffering=1) as recv):
        origin = time.monotonic_ns()
        proc = subprocess.Popen([exe], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        parent = str(proc.pid)
        save(out / "started.jsonl", name=name, pid=proc.pid, exe=str(exe))
        print(start, name, parent, flush=True)

        def watch():
            while not stop.wait(2):
                try:
                    if time.time() > deadline - 8:
                        raise RuntimeError("window ending")
                    desktop(out, parent)
                except Exception as exc:
                    errors.append(str(exc))
                    proc.terminate()
                    return

        thread = threading.Thread(target=watch, daemon=True)
        thread.start()
        verified = False
        try:
            for index, line in enumerate(proc.stdout, 1):
                received = time.monotonic_ns() - origin
                log.write(line)
                print(index, received, file=recv)
                if not verified and b"reader-long.pdf 1120x760 DPR 2" in line:
                    if PDF[:16].encode() not in line:
                        raise RuntimeError("wrong rendered document")
                    identity(out, name, parent, exe, hashes)
                    verified = True
        except BaseException:
            proc.terminate()
            raise
        finally:
            rc = proc.wait()
            stop.set()
            thread.join()
            save(out / "runs.jsonl", name=name, pid=proc.pid, start=start, end=now(),
                 rc=rc, verified=verified, errors=errors)
    text = (out / (name + ".log")).read_text(errors="replace")
    if errors or not verified or any(e in text for e in ("requires visible", "visibility sequence", "hide timing")):
        raise RuntimeError(f"stopped after {name}: {errors}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for label in ("output", "raw", "trace"):
        parser.add_argument(label, type=Path)
    parser.add_argument("--until", required=True, type=float, help="exclusive deadline, Unix seconds")
    args = parser.parse_args()
    out = args.output
    out.mkdir()
    plan = out / "plan"
    plan.write_text("".join(n + "\n" for n in PLAN))
    raw, trace = args.raw.resolve(), args.trace.resolve()
    hashes = {p: sha(p) for exe in (raw, trace) for p in (exe, exe.with_name("pdfx-pdf-worker"))}
    if hashes[raw] == hashes[trace] or hashes[raw.with_name("pdfx-pdf-worker")] != hashes[trace.with_name("pdfx-pdf-worker")]:
        raise RuntimeError("need distinct shells and identical workers")
    save(out / "binaries.jsonl", files={str(p): h for p, h in hashes.items()})
    try:
        for name in PLAN:
            run(out, name, raw if "-raw-" in name else trace, hashes, args.until)
        desktop(out)
    finally:
        summaries = replay(out, plan, out / "ledger")
    if any(sha(p) != h for p, h in hashes.items()):
        raise RuntimeError("binary changed during test")
    for result in summaries:
        print(result)
        if "-wheel-" in result["name"] and not result["positive"]:
            raise SystemExit(1)
        if "-wheel-" not in result["name"] and (result["rc"] != 0 or result["states"] != {"pass": 12} or result["gaps"]):
            raise SystemExit(1)


if __name__ == "__main__":
    main()
