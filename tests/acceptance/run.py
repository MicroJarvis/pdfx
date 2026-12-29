"""Offline macOS acceptance. Run at the repo root after npm ci and PDFium setup."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from controls import generate_variants, check_variants
from fixtures import generate
from gateway import loopback, offline_reader
from score import score

ROOT = Path.cwd()
LIB = Path("Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib")
WORKER = ROOT / "target/release/pdfx-pdf-worker"


def stamp(file):
    return [hashlib.sha256(file.read_bytes()).hexdigest(), file.stat().st_mtime_ns]


def stamps(root):
    return {str(p): stamp(p) for p in sorted([*Path("tests").rglob("*.pdf"),
                                              *root.glob("*.pdf"), Path("target/reader-long.pdf")])}


def run(out, label, args, env, timeout=240, cwd=ROOT):
    path = out / (label + ".log")
    print(label, "→", path, flush=True)
    start = time.monotonic()
    with path.open("x") as log:
        p = subprocess.Popen(args, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT,
                             start_new_session=True)
        try:
            code = p.wait(timeout)
        except BaseException:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
            raise
    with (out / "exits.tsv").open("a") as f:
        print(label, code, round(time.monotonic()-start, 3), sep="\t", file=f)
    text = path.read_text()
    if code:
        print(text[-3000:], file=sys.stderr)
        raise subprocess.CalledProcessError(code, args)
    return text


def main():
    if not __debug__ or sys.version_info < (3, 11) or (platform.system(), platform.machine()) != ("Darwin", "arm64"):
        raise SystemExit("Requires macOS arm64 and Python 3.11+ with assertions enabled")
    assert (ROOT / "src-tauri").is_dir() and Path("node_modules/.bin/vitest").is_file()
    out = Path(tempfile.mkdtemp(prefix="pdfx-acceptance-")).resolve()
    print("evidence", out, flush=True)
    home = out / "home"
    home.mkdir(mode=0o700)
    (home / LIB).parent.mkdir(parents=True)
    shutil.copyfile(Path.home() / LIB, home / LIB)
    assert stamp(home / LIB)[0] == "fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8"
    root = home / "gold"
    root.mkdir()
    env = {k: v for k, v in os.environ.items()
           if k in ("PATH", "LANG", "LC_ALL", "RUSTUP_HOME", "CARGO_HOME", "CHROME_BIN",
                    "PLAYWRIGHT_BROWSERS_PATH", "DEVELOPER_DIR", "SDKROOT")}
    for key, suffix in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup"),
                        ("PLAYWRIGHT_BROWSERS_PATH", "Library/Caches/ms-playwright")]:
        env.setdefault(key, str(Path.home() / suffix))
    env.update(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(home), CARGO_NET_OFFLINE="true",
               PDFX_GOLDEN_ROOT=str(root), PDFX_SECURITY_TEST_WORKER=str(WORKER),
               PDFX_ANNOTATION_TEST_WORKER=str(WORKER), npm_config_offline="true")
    run(out, "chrome", ["node", "--input-type=module", "-e",
        'import {chrome} from "./tests/browser.mjs"; if (!chrome) throw Error("Chrome unavailable")'], env)
    run(out, "generate-long", ["node", ROOT / "tests/reader-fixtures.mjs"], env, cwd=out)
    generated, long = out / "target/reader-long.pdf", ROOT / "target/reader-long.pdf"
    long.parent.mkdir(exist_ok=True)
    if not long.exists():
        with long.open("xb") as f:
            f.write(generated.read_bytes())
    assert stamp(long)[0] == stamp(generated)[0]
    samples = generate(root)
    variants = home / "variants"
    generate_variants(variants, samples[17])
    extra = {str(p): stamp(p) for p in variants.glob("*.pdf")}
    (out / "variants-before.json").write_text(json.dumps(extra, indent=2))
    before = stamps(root)
    assert len(before) >= 56
    (out / "before.json").write_text(json.dumps(before, indent=2))
    try:
        run(out, "release", ["cargo", "build", "--release", "--locked", "-p", "pdfx-pdf-worker"], env)
        run(out, "frontend", ["npm", "run", "build"], env)
        run(out, "shell", ["cargo", "build", "--locked", "-p", "pdfx", "--features", "reader-trace"], env)
        shell = out / "app/debug"
        shell.mkdir(parents=True)
        shutil.copy2(ROOT / "target/debug/pdfx", shell / "pdfx")
        shutil.copy2(WORKER, shell / WORKER.name)
        assert stamp(WORKER)[0] == stamp(shell / WORKER.name)[0]
        print("release SHA-256", stamp(WORKER)[0], flush=True)
        # The WebView executable always resolves its sibling worker. Only the
        # app profile, synthetic fixture grants and the driver are debug-only.
        with offline_reader() as endpoint:
            for fixture, file in [("rotations", "rotations"), ("units", "units"), ("index", "paper"),
                                  ("long", "reader-long"), ("offline", "01")]:
                text = run(out, fixture, [shell / "pdfx", "-AppleShowScrollBars", "WhenScrolling"],
                           dict(env, PDFX_TRACE_BACKGROUND="1", PDFX_SMOKE_FIXTURE=fixture, MAGPIE_ADDR=endpoint), 130)
                assert f"WebView smoke: {file}.pdf passed" in text
                if fixture == "offline":
                    digest = samples[0]["sha256"]
                    companion, = home.rglob(digest + ".pdfx.json")
                    data = json.loads(companion.read_text())
                    note, = data["annotations"]
                    assert data["doc_sha256"] == digest and note["body"] == "**Offline**"
                    assert note["kind"] == "highlight" and "Control" not in note["excerpt"]
                    assert "Sample 2 recorded 5 events." in note["excerpt"]
                    assert data["anchors"][0]["rects"][0]["page"] == 1
                if fixture == "index":
                    states = [json.loads(s.removeprefix("Index viewport "))["status"]
                              for s in text.splitlines() if s.startswith("Index viewport ")]
                    assert all(not s["error"] for s in states) and {s["cached"] for s in states if s["pages"] == 15} == {False, True}

        def rust(label, args, count, **extra):
            output = run(out, label, ["cargo", "test", "--locked", *args], dict(env, **extra), 360)
            passed = sum(int(n) for n in re.findall(r"test result: ok\. (\d+) passed", output))
            assert passed >= count, (label, passed, count)
            print(label, "passed", passed, flush=True)

        def native(label, case, **extra):
            rust(label, ["-p", "pdfx", "--bin", "pdfx", case, "--", "--ignored", "--nocapture"], 1, **extra)

        native("corpus", "golden_corpus")
        score(root, samples)
        native("variants", "golden_variants", PDFX_GOLDEN_ROOT=str(variants))
        check_variants(variants)
        manifest = out / "backfill.tsv"
        with manifest.open("x") as table:
            for row in samples:
                wanted = ["", "", ""] if row["downgrade"] else [row[k] for k in ("author", "venue", "year")]
                print(root / f"{row['id']:02}.pdf", *wanted, file=table, sep="\t")
        native("backfill", "offline_metadata_backfill", PDFX_METADATA_RUN=str(out / "library"),
               PDFX_METADATA_INPUT=str(manifest), PDFX_METADATA_WORKER=str(WORKER))
        rows = json.loads((out / "library/rows.json").read_text())
        assert [r["docId"] for r in rows] == ["sha256:" + r["sha256"] for r in samples]
        run(out, "reference", ["swift", "tests/acceptance/reference.swift", root], env)
        for phase in ("write", "read"):
            native("anchors-" + phase, "reopen_twenty", PDFX_GOLDEN_PHASE=phase)
        run(out, "project", ["node", "tests/acceptance/project.mjs", root], env)
        run(out, "controls", ["python3", "-B", "tests/acceptance/controls.py", root], env)
        with loopback(root) as port:
            native("protocols", "gateway_matrix", PDFX_MATRIX_PORT=port)
        native("carrier", "isolated_carrier")
        rust("native", ["-p", "pdfx", "--bin", "pdfx", "--", "--nocapture"], 54)
        rust("transport", ["-p", "pdfx-assistant", "-p", "pdfx-geometry", "-p", "pdfx-contracts",
                           "-p", "pdfx-paper",
                           "-p", "pdfx-library", "--", "--nocapture"], 111)
        for ignored, count in [(False, 6), (True, 2)]:
            rust("stress" if ignored else "hard",
                 ["-p", "pdfx-pdf-worker", "--test", "index", "hard::", "--", "--nocapture"]
                 + (["--ignored"] if ignored else []), count)
        run(out, "trace", ["node", "tests/check-reader-trace.mjs"], env)
        for test, count in [("test_trace_ledger", 7), ("perf/test_r2", 5), ("perf/test_review", 5)]:
            checks = run(out, test.split("/")[-1], ["python3", "-B", "tests/" + test + ".py", "-v"], env)
            total = re.search(r"Ran (\d+) tests", checks)
            assert total and int(total[1]) >= count and "OK" in checks.splitlines()
        result = out / "vitest.json"
        run(out, "browser", ["node_modules/.bin/vitest", "run", "--reporter=json", "--outputFile", result], env, 480)
        suite = json.loads(result.read_text())
        assert suite["success"] and suite["numPassedTests"] == suite["numTotalTests"] >= 186
        names = {Path(row["name"]).name for row in suite["testResults"]}
        assert {p.name for p in Path("tests").glob("*browser.test.mjs")} <= names
        cases = [t["title"] for row in suite["testResults"] for t in row["assertionResults"]]
        assert "B2 chooses either answer directly from the page before any forward jump" in cases
        assert "B2 hides expired backlinks after reopening and counts only current answers" in cases
        assert "B2 follows 20 low anchors, finds the right answer among siblings and returns" in cases
        print("Vitest", suite["numPassedTests"], flush=True)
        output = run(out, "zotero", ["node", "tests/zotero-smoke.mjs"],
                     dict(env, CARGO_TARGET_DIR=str(shell.parent)), 780)
        directions = [json.loads(line)["direction"] for line in output.splitlines() if line.startswith('{"direction"')]
        assert directions == ["local", "zotero"]
    finally:
        after = stamps(root)
        (out / "after.json").write_text(json.dumps(after, indent=2))
        end = {str(p): stamp(p) for p in variants.glob("*.pdf")}
        (out / "variants-after.json").write_text(json.dumps(end, indent=2))
        assert extra == end and len(extra) == 8, "variant bytes or nanosecond mtime changed"
        print("variants preserved", len(end), flush=True)
        assert before == after, "PDF bytes or nanosecond mtime changed"
        print("preserved", len(before), flush=True)
    print("PASS", out)


if __name__ == "__main__":
    main()
