"""Offline release audit for the reviewed arm64 snapshot. Requires Python 3.11+."""
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SBOM = Path("docs/14-m3-s4-sbom.json")
REVIEWED = "b6d6d5dbc3401f8f7361de5599fa380598f05492b17a7efafd22869a805cd25a"
NOTICE = Path("THIRD_PARTY_NOTICES.md")
REPORT = Path("docs/npm-license-report.md")
PDFIUM = Path.home() / "Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64"
BINS = ("pdfx", "pdfx-pdf-worker")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(path):
    return sha(path.read_bytes())


def read(path):
    return json.loads(path.read_bytes())


def run(*args):
    return subprocess.check_output(args, text=True, cwd=ROOT).strip()


def allowed(expression, name):
    # r-efi has an unselected LGPL alternative. The reviewed SBOM also pins
    # every exact expression, so new licenses always require review.
    require(expression and not re.search(r'(?i)\bA?GPL|general public license|unknown|unlicensed|noassertion',
                                         expression), f"forbidden or missing license: {name} {expression}")


def graph(name):
    args = ["cargo", "tree", "--locked", "--offline", "--prefix", "none",
            "--format", "{p}", "--edges", "normal,no-proc-macro", "-p", name,
            "--target", "aarch64-apple-darwin"]
    if name == "pdfx":
        args += ["--features", "custom-protocol"]
    return {tuple(line.split()[:2]) for line in run(*args).splitlines()}


def crates(bom):
    meta = json.loads(run("cargo", "metadata", "--offline", "--locked", "--format-version", "1"))
    trees = {name: graph(name) for name in BINS}
    rows = {(r["name"], r["version"]): r for r in bom["rust"]}
    archives = {}
    for package in meta["packages"]:
        if not package["source"]:
            require(package["id"] in meta["workspace_members"], "unreviewed path crate")
            continue
        name, version = package["name"], package["version"]
        row = rows.pop((name, version))
        normal = [n for n, g in trees.items() if (name, "v" + version) in g]
        require(row.get("normal", []) == normal, f"normal graph drift: {name}")
        allowed(package["license"], name)
        require(row["license"] == re.sub(r" */ *", " OR ", package["license"]), name)
        src = Path(package["manifest_path"]).parent
        archive = src.parents[2] / "cache" / src.parent.name / (src.name + ".crate")
        require(digest(archive) == row["sha256"], f"crate checksum: {name}")
        archives[src.name] = archive
        # Check extracted source and manifests, including local cache edits.
        with tarfile.open(archive) as tar:
            for member in tar:
                if member.isfile() and (member.name.endswith((".rs", "/Cargo.toml"))
                                        or "/LICENSE" in member.name):
                    file = src.parent / member.name
                    require(file.read_bytes() == tar.extractfile(member).read(), member.name)
    require(not rows, "incomplete Cargo metadata")
    print("Rust", len(archives), "normal graphs including workspace", {k: len(t) for k, t in trees.items()})
    return archives["option-ext-0.2.0"]


def npm_report(rows):
    summary = """# PDFX npm 许可证清单

package-lock.json 全平台 211 个第三方路径。dist 为 Vite 生产块中非空模块所属的 87 个包。
helper 为 Vite 的 modulepreload 和 Rolldown 的 runtime 两段生成代码，仅这些辅助代码随包。
dev/platform 为其余 82 个开发、测试和可选平台条目，含 lightningcss 及其 11 个平台包
（MPL-2.0）、TypeScript 与 Vitest。unbundled 为其余 40 个非 dev 路径，含类型和被裁剪的模块。
KaTeX 的 CSS 与字体另核对，字体适用 OFL-1.1。@tauri-apps/api 自带 tslib 许可见根声明。
本快照没有 GPL 或 AGPL 项。运行 npm run build 后执行 python3 scripts/license_audit.py 校验。

| 锁文件路径 | 版本 | SPDX | 范围 |
|---|---|---|---|
"""
    return summary + "".join(
        f"| {r['path']} | {r['version']} | {r['license']} | {r['scope']} |\n" for r in rows)


def snapshot(base):
    bom = read(base / SBOM)
    for category in ("rust", "npm", "pdfium", "embedded", "pdfiumFonts"):
        for row in bom[category]:
            allowed(row.get("license"), row.get("name", row.get("file")))
    require(digest(base / SBOM) == REVIEWED, "SBOM differs from reviewed inventory")
    lock = tomllib.loads((base / "Cargo.lock").read_text())["package"]
    for p in lock:
        if "license" in p:
            allowed(p["license"], p["name"])
    require(sorted((p["name"], p["version"], p["checksum"]) for p in lock if "source" in p)
            == sorted((r["name"], r["version"], r["sha256"]) for r in bom["rust"]), "Cargo.lock mismatch")
    npm = read(base / "package-lock.json")["packages"]
    npm.pop("")
    for r in bom["npm"]:
        p = npm.pop(r["path"])
        allowed(p.get("license"), r["path"])
        require(all(p[k] == r[k] for k in ("version", "license", "integrity")), r["path"])
    require(not npm, "unreviewed npm packages")
    require((base / REPORT).read_text() == npm_report(bom["npm"]), "stale npm report")
    text = (base / NOTICE).read_text()
    for marker in ("Simon Ochsenreither", "Resources/option-ext-0.2.0.crate",
                   "Independent JPEG Group", "FreeType License (FTL)", "PDFBox", "pdf.js",
                   "Decoding of PNG predictors.", "SIL OPEN FONT LICENSE"):
        require(marker in text, "missing notice: " + marker)
    hayro = next(r for r in bom["rust"] if r["name"] == "hayro-syntax")
    require(sha(hayro["noticeText"].encode()) == hayro["upstreamNoticeSHA256"]
            and "\n".join(line.rstrip() for line in hayro["noticeText"].splitlines()) in text,
            "Hayro root notice drift")
    blocks = {sha(x.encode()) for x in re.findall(r"~~~~~~~~~~text\n(.*?)\n~~~~~~~~~~", text, re.S)}
    for row in bom["rust"] + bom["npm"] + bom["pdfium"]:
        for key, value in row.get("notices", {}).items():
            require(value in blocks, "missing license text: " + row["name"] + "/" + key)
    for file, expected in bom["sha256"].items():
        require(digest(base / file) == expected, f"reviewed file changed: {file}")
    return bom


def frontend(bom):
    modules = read(ROOT / "target/vite-modules.json")
    rows = {r["path"]: r for r in bom["npm"]}
    included = set()
    for file, length in modules.items():
        if file.startswith("node_modules/") and length:
            included.add(next(str(p) for p in Path(file).parents if str(p) in rows))
    require(included == {k for k, r in rows.items() if r["scope"] == "dist"}, "module scope changed")
    require(sha(json.dumps(modules, sort_keys=True).encode()) == bom["modulesSHA256"], "Vite output changed")
    assets = {str(f.relative_to(ROOT)): digest(f) for f in (ROOT / "dist").rglob("*") if f.is_file()}
    require(assets == bom["dist"], "dist asset drift")
    for k in included | {k for k, r in rows.items() if r["scope"] == "helper"}:
        p = read(ROOT / k / "package.json")
        require(all(p[i] == rows[k][i] for i in ("name", "version", "license")), k)
    print("npm", Counter(r["scope"] for r in rows.values()), "dist", len(assets))


def pdfium(bom, folder):
    files = bom["pdfiumBuild"]["files"]
    actual = {str(p.relative_to(folder)) for p in (folder / "licenses").iterdir()}
    require(len(actual) == 18 and actual == {f for f in files if f.startswith("licenses/")}, "PDFium list")
    for path, expected in files.items():
        require(digest(folder / path) == expected, "PDFium input drift: " + path)
    print("PDFium 8179 archive inputs verified, 18 notices")


def audit():
    bom = snapshot(ROOT)
    pdfium(bom, PDFIUM)
    archive = crates(bom)
    frontend(bom)
    return bom, archive


def negative_controls():
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        for file in [SBOM, REPORT, *read(ROOT / SBOM)["sha256"]]:
            (base / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / file, base / file)
        snapshot(base)
        for file, old, new, diagnostic in [
            ("package-lock.json", '"license": "MIT"', '"license": "GPL-3.0-only"', "forbidden"),
            ("Cargo.lock", 'name = "option-ext"', 'name = "option-ext"\nlicense = "GPL-3.0-only"', "forbidden"),
            (SBOM, '"license": "MIT"', '"license": "AGPL-3.0-only"', "forbidden"),
            (NOTICE, "FreeType License (FTL)", "", "missing notice"),
            (NOTICE, "Independent JPEG Group", "", "missing notice"),
            (NOTICE, "Decoding of PNG predictors.", "", "missing notice"),
            (NOTICE, "Resources/option-ext-0.2.0.crate", "", "missing notice"),
        ]:
            path = base / file
            original = path.read_text()
            require(old in original, "invalid control")
            path.write_text(original.replace(old, new))
            result = subprocess.run([sys.executable, __file__, "--snapshot", tmp],
                                    capture_output=True, text=True)
            path.write_text(original)
            print("negative", file, "exit", result.returncode, result.stderr.strip())
            require(result.returncode == 1 and diagnostic in result.stderr, "control did not trip expected gate")


if __name__ == "__main__":
    try:
        if len(sys.argv) == 3 and sys.argv[1] == "--snapshot":
            snapshot(Path(sys.argv[2]))
        else:
            require(sys.argv[1:] in ([], ["--self-test"]), "usage: license_audit.py [--self-test]")
            audit()
            if sys.argv[1:]:
                negative_controls()
            print("PASS")
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit("FAIL: " + str(error))
