"""Mount, install, run and independently check the signed release in an empty HOME."""
import json
import os
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path

from license_audit import ROOT, digest, read, require, run, snapshot
from package_macos import LIB, command, describe, verify

sys.path.insert(0, str(ROOT / "tests/acceptance"))
from fixtures import make

ID = "com.microjarvis.pdfx"


def observe(process, app):
    exe = app / "Contents/MacOS/pdfx"
    worker = exe.with_name("pdfx-pdf-worker")
    lib = app / "Contents/Frameworks" / LIB
    # Require real executable mappings. App stdout alone cannot satisfy this.
    for _ in range(100):
        if process.poll() is not None:
            break
        listing = run("ps", "-axo", "pid=,ppid=,command=")
        for line in listing.splitlines():
            fields = line.split(None, 2)
            if len(fields) != 3 or fields[1] != str(process.pid) or fields[2] != str(worker):
                continue
            pid = fields[0]
            result = subprocess.run(["lsof", "-a", "-p", pid, "-d", "txt", "-Fn"],
                                    capture_output=True, text=True)
            paths = {line[1:] for line in result.stdout.splitlines() if line.startswith("n")}
            if str(lib) not in paths:
                continue
            require(str(worker) in paths and {p for p in paths if p.endswith(LIB)} == {str(lib)},
                    "unexpected worker mapping")
            parent = run("lsof", "-a", "-p", str(process.pid), "-d", "txt", "-Fn")
            require("n" + str(exe) in parent.splitlines(), "wrong executable")
            print("parent lsof", parent)
            print("parent", process.pid, exe, "child", line.strip())
            print(result.stdout)
            return pid
        time.sleep(.06)
    return None


def launch(home, app, doc):
    cache = home / "Library/Caches" / ID
    require(not cache.exists(), "cache is not empty")
    temp = home / "tmp"
    temp.mkdir()
    env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(temp) + "/",
               PATH="/usr/bin:/bin:/usr/sbin:/sbin")
    print("clean launch", env, "cache present", cache.exists())
    exe = app / "Contents/MacOS/pdfx"
    with tempfile.TemporaryFile() as log:
        process = subprocess.Popen([exe, "--check-installation"], cwd=home, env=env,
                                   start_new_session=True, stdout=log, stderr=subprocess.STDOUT)
        try:
            child = observe(process, app)
            process.wait(timeout=60)
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
            log.seek(0)
            output = log.read().decode(errors="replace")
            print(output)
        require(process.returncode == 0 and child, f"exit {process.returncode}, observed worker {child}")
        result, = [json.loads(l[8:]) for l in output.splitlines() if l.startswith("INSTALL ")]
        require(result["docId"] == doc == result["reopened"], "reopen identity")
        require(result["pixels"]["ink"] > 100 and result["pixels"]["paper"] > 100, "no page ink")
        require("disparity" in result["body"] and result["citation"] == "Notes on vision", "IPC")
    for _ in range(50):
        listing = run("ps", "-axo", "pid=,command=")
        if not any(str(app) in line or line.split(None, 1)[0] == child for line in listing.splitlines()):
            break
        time.sleep(.1)
    else:
        raise RuntimeError("residual installation process")
    require(list(home.rglob(LIB)) == [app / "Contents/Frameworks" / LIB],
            "external PDFium")
    print("exit 0, residual installed workers 0")


def inspect_data(home, pdf, doc):
    cache = home / "Library/Caches" / ID
    local = home / "Library/Application Support" / ID
    catalog = local / "papers.sqlite"
    archive = local / "library" / (doc[7:] + ".pdf")
    with closing(sqlite3.connect((catalog).as_uri() + "?mode=ro", uri=True)) as db:
        row, = db.execute("SELECT doc_id, path, title, page_count, author, instr(body_text,'disparity'), managed FROM papers")
        print("catalog", row)
        require(row[:5] == (doc, str(archive), "Depth from stereo baselines", 4, "Mira Chen")
                and row[5] > 0 and row[6] == 1 and digest(archive) == doc[7:], "catalog mismatch")
    with closing(sqlite3.connect((cache / "text/cache.sqlite").as_uri() + "?mode=ro", uri=True)) as db:
        pages = db.execute("SELECT page_index, logical_text FROM text_page ORDER BY page_index").fetchall()
        require([p for p, _ in pages] == list(range(4)) and "disparity" in pages[0][1], "text cache")
        print("text lengths", [len(t) for _, t in pages])
    note = home / "Library/Application Support" / ID / "annotations" / (doc[7:] + ".pdfx.json")
    data = read(note)
    entry, = data["annotations"]
    require(data["doc_sha256"] == doc[7:] and data["revision"] == 1 and entry["kind"] == "highlight"
            and entry["body"] == "**PDFX24**" and "Sample" in entry["excerpt"], "note mismatch")
    print("companion", note, digest(note), entry)


def smoke(dmg):
    bom = snapshot(ROOT)
    command("codesign", "--verify", "--strict", "--verbose=2", dmg)
    command("hdiutil", "verify", dmg)
    print("image", dmg, digest(dmg))
    with tempfile.TemporaryDirectory(prefix="pdfx-install-", dir="/private/tmp") as directory:
        home = Path(directory)
        volume = home / "volume"
        app = home / "PDFX.app"
        command("hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", volume, dmg)
        try:
            require(os.readlink(volume / "Applications") == "/Applications", "Applications alias")
            command("ditto", volume / app.name, app)
        finally:
            command("hdiutil", "detach", volume)
        require(describe(app) == (dmg.parent / "app.sha256").read_bytes(), "installed files changed")
        verify(app, bom)
        fixture = read(ROOT / "tests/acceptance/gold.json")[0]
        pdf = home / "01.pdf"
        pdf.write_bytes(make(1, fixture)[0])
        pdf.chmod(0o400)
        before = digest(pdf), pdf.stat().st_mtime_ns
        require(before[0] == fixture["sha256"], "fixture drift")
        doc = "sha256:" + before[0]
        launch(home, app, doc)
        inspect_data(home, pdf, doc)
        after = digest(pdf), pdf.stat().st_mtime_ns
        print("original PDF SHA256/mtime_ns", before, after)
        require(before == after, "original changed")
    require(not home.exists(), "installation cleanup")
    print("PASS detached, removed", home)


if __name__ == "__main__":
    require(len(sys.argv) == 2, "usage: smoke_macos.py /path/to/PDFX.dmg")
    smoke(Path(sys.argv[1]).resolve())
