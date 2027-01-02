"""Build and seal a local-only Apple Silicon app and compressed disk image."""
import os
import platform
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from license_audit import (BINS, NOTICE, PDFIUM, ROOT, SBOM, audit, check_notice_blocks,
                           check_pdfium_links, digest, read, require, run, sha, supplements)

LIB = "libpdfium.dylib"
SOURCE = "option-ext-0.2.0.crate"


def command(*args):
    print("+", *args, flush=True)
    subprocess.run(args, check=True)


def inventory(app):
    files = {}
    for p in sorted(app.rglob("*")):
        require(not p.is_symlink(), f"unexpected symlink {p}")
        if p.is_file():
            files[p.relative_to(app).as_posix()] = digest(p)
    return files


def describe(app):
    files = inventory(app)
    size = sum((app / k).stat().st_size for k in files)
    data = "".join(f"{v}  {k}\n" for k, v in files.items()).encode()
    print(app, size, "bytes, SHA256(sorted SHA256 manifest)", sha(data))
    return data


def payload(path):
    # Apple ld already emitted LC_CODE_SIGNATURE. Ignore only the signature
    # blob, its size and the corresponding __LINKEDIT file/VM sizes.
    data = bytearray(path.read_bytes())
    require(data[:4] == bytes.fromhex("cffaedfe"), path)
    offset = 32
    limit = None
    for _ in range(struct.unpack_from("<I", data, 16)[0]):
        cmd, size = struct.unpack_from("<II", data, offset)
        if cmd == 0x19 and data[offset + 8:offset + 24].rstrip(b"\0") == b"__LINKEDIT":
            for pos in (32, 48):
                struct.pack_into("<Q", data, offset + pos, 0)
        if cmd == 0x1d:
            limit, length = struct.unpack_from("<II", data, offset + 8)
            require(limit + length == len(data), "unexpected signature extent")
            struct.pack_into("<I", data, offset + 12, 0)
        offset += size
    require(limit and limit > offset, f"missing signature in {path}")
    return sha(data[:limit])


def link_evidence(name, link_map, bom):
    objects, symbols = link_map.read_text(errors="replace").split("# Symbols:")
    live = symbols.split("# Dead Stripped")[0]
    owners = set(re.findall(r"^0x\w+\s+0x\w+\s+\[ *(\d+)\]", live, re.M))
    linked = set()
    for number, path in re.findall(r"^\[ *(\d+)\] (.+\.rlib)\(", objects, re.M):
        if number not in owners or "/rustlib/" in path:
            continue
        archive = Path(path)
        deps = archive.with_name(archive.stem[3:] + ".d")
        source = deps.read_text().splitlines()[0]
        match = re.search(r"/registry/src/[^/]+/([^/]+)/", source)
        if match:
            linked.add(match[1])
        else:
            require(archive.name.startswith("libpdfx"), "unknown archive " + path)
    expected = {r["name"] + "-" + r["version"] for r in bom["rust"] if name in r.get("linked", [])}
    require(linked == expected, f"{name} ld map drift: {linked ^ expected}")
    print(name, "live registry archive owners", len(linked), sorted(linked))


def check_library(lib, bom):
    require(digest(lib) == bom["pdfiumBuild"]["signedSHA256"], "signed PDFium hash mismatch")
    data = lib.read_bytes()
    for font in bom["pdfiumFonts"]:
        i = font["offset"]
        require(sha(data[i:i + font["size"]]) == font["sha256"], font["file"])
    for token in (b"FREETYPE_PROPERTIES", b"openjpeg.h", b"FlateDecode", b"JBIG2Decode",
                  b"JPXDecode", b"DCTDecode", b"LZWDecode", b"invalid distance too far back",
                  b"not an ICC profile", b"timedownlifeleftbackcodedatashow"):
        require(token in data, token)
    print("PDFium signed", digest(lib), "fonts", len(bom["pdfiumFonts"]), "codec markers verified")


def verify(app, bom):
    command("codesign", "--verify", "--deep", "--strict", "--verbose=2", app)
    root = app / "Contents"
    resources = root / "Resources"
    for file in [SBOM, NOTICE]:
        packaged = resources / file.name
        require(digest(packaged) == digest(ROOT / file), file)
        print("Resource SHA256", digest(packaged), packaged)
    hayro = next(r for r in bom["rust"] if r["name"] == "hayro-syntax")
    require(digest(resources / "Hayro-NOTICE.md") == hayro["upstreamNoticeSHA256"], "Hayro")
    option = next(r for r in bom["rust"] if r["name"] == "option-ext")
    require(digest(resources / SOURCE) == option["sha256"], SOURCE)
    require(digest(resources / "COPYRIGHT-library.html") == bom["embedded"][-1]["noticeSHA256"],
            "Rust standard library notice")
    for file, expected in bom["pdfiumBuild"]["files"].items():
        if not file.startswith("lib/"):
            require(digest(resources / "PDFium" / file) == expected, file)
    expected_files = {"Info.plist", "_CodeSignature/CodeResources", "Frameworks/" + LIB}
    expected_files.update("MacOS/" + n for n in BINS)
    expected_files.update("Resources/" + n for n in (
        "PDFX.icns", "COPYRIGHT-library.html", SOURCE, SBOM.name, NOTICE.name, "Hayro-NOTICE.md"))
    expected_files.update("Resources/PDFium/" + f for f in bom["pdfiumBuild"]["files"]
                          if not f.startswith("lib/"))
    packaged_bom = read(resources / SBOM.name)
    for path, data in supplements(packaged_bom).items():
        file = resources / path
        require(file.read_bytes() == data, f"supplement mismatch: {file}")
        expected_files.add(file.relative_to(root).as_posix())
        print("Resource SHA256", digest(file), file)
    require(set(inventory(root)) == expected_files, "unexpected bundle contents")
    lib = root / "Frameworks" / LIB
    check_library(lib, bom)
    check_pdfium_links(packaged_bom, lib)
    check_notice_blocks((resources / NOTICE).read_text(), packaged_bom["pdfium"])
    for file in [lib, *(root / "MacOS" / name for name in BINS)]:
        require(run("lipo", "-archs", file) == "arm64", file)
        command("codesign", "--verify", "--strict", "--verbose=2", file)
        info = subprocess.check_output(["codesign", "-dv", "--verbose=4", file],
                                       text=True, stderr=subprocess.STDOUT)
        print(info)
        require("Signature=adhoc" in info, file)
        if file != lib:
            symbols = run("nm", "-a", file)
            require("option_ext" not in symbols and b"option-ext-0.2.0" not in file.read_bytes(),
                    "review option-ext inclusion")
            print(file.name, "nm symbols", len(symbols.splitlines()), "option_ext absent")
        listing = run("otool", "-L", file)
        print(listing)
        for line in listing.splitlines()[1:]:
            dep = line.strip().split(" (compatibility")[0]
            require(dep.startswith(("/System/Library/", "/usr/lib/")) or
                    (file == lib and dep == "@rpath/" + LIB), f"external dependency {dep}")
        require("cmd LC_RPATH" not in run("otool", "-l", file), f"unexpected rpath in {file}")


def icon(source, resources):
    with tempfile.TemporaryDirectory() as tmp:
        icons = Path(tmp) / "PDFX.iconset"
        icons.mkdir()
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                pixels = str(size * scale)
                suffix = "@2x" if scale == 2 else ""
                run("sips", "-z", pixels, pixels, source, "--out",
                    icons / f"icon_{size}x{size}{suffix}.png")
        command("iconutil", "-c", "icns", icons, "-o", resources / "PDFX.icns")


def bundle_version(fallback):
    try:
        short_sha = run("git", "rev-parse", "--short=8", "HEAD")
    except (OSError, subprocess.CalledProcessError):
        return fallback
    return short_sha or fallback


def package(out):
    require(platform.system() == "Darwin" and platform.machine() == "arm64", "arm64 Mac required")
    require(not out.is_relative_to(ROOT) and "," not in str(out), "use fresh external path without commas")
    out.mkdir(parents=True, exist_ok=False)
    os.chdir(ROOT)
    os.environ.update(CARGO_NET_OFFLINE="true", npm_config_offline="true", npm_config_audit="false")
    config = read(ROOT / "src-tauri/tauri.conf.json")
    pkg = read(ROOT / "package.json")
    name = config["productName"]
    version = config["version"]
    require(version == pkg["version"],
            f"version mismatch: tauri.conf.json={version} package.json={pkg['version']}")
    build_version = bundle_version(version)
    app = out / (name + ".app")
    root = app / "Contents"
    res = root / "Resources"
    mac = root / "MacOS"
    lib = root / "Frameworks" / LIB
    for folder in (res, mac, lib.parent, res / "PDFium"):
        folder.mkdir(parents=True)
    command("npm", "run", "build")
    bom, archive = audit()
    shutil.copyfile(ROOT / "target/vite-modules.json", out / "vite-modules.json")
    originals = {lib: PDFIUM / "lib" / LIB}
    for binary in reversed(BINS):
        link_map = out / (binary + ".map")
        args = ["cargo", "rustc", "--locked", "--offline", "--release", "-p", binary, "--bin", binary]
        if binary == "pdfx":
            args += ["--features", "custom-protocol"]
        command(*args, "--", "-C", "link-arg=-Wl,-map," + str(link_map))
        link_evidence(binary, link_map, bom)
        originals[mac / binary] = ROOT / "target/release" / binary
    for dest, src in originals.items():
        shutil.copy(src, dest)
        require(digest(dest) == digest(src), dest)
    for f in (NOTICE, SBOM):
        shutil.copyfile(ROOT / f, res / f.name)
    hayro = next(r for r in bom["rust"] if r["name"] == "hayro-syntax")
    (res / "Hayro-NOTICE.md").write_bytes(hayro["noticeText"].encode())
    shutil.copyfile(archive, res / SOURCE)
    shutil.copyfile(Path(run("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html",
                    res / "COPYRIGHT-library.html")
    for f in ("args.gn", "VERSION", "LICENSE"):
        shutil.copyfile(PDFIUM / f, res / "PDFium" / f)
    shutil.copytree(PDFIUM / "licenses", res / "PDFium/licenses")
    for path, data in supplements(bom).items():
        file = res / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(data)
    icon(ROOT / "src-tauri" / config["bundle"]["icon"][0], res)
    (root / "Info.plist").write_bytes(plistlib.dumps(dict(
        CFBundleIdentifier=config["identifier"], CFBundleName=name, CFBundleDisplayName=name,
        CFBundleExecutable="pdfx", CFBundleIconFile="PDFX.icns", CFBundlePackageType="APPL",
        CFBundleShortVersionString=version, CFBundleVersion=build_version, NSHighResolutionCapable=True,
        LSMinimumSystemVersion=config["bundle"]["macOS"]["minimumSystemVersion"])))
    for item in (lib, mac / BINS[1], app):
        command("codesign", "--force", "--sign", "-", "--timestamp=none", item)
    for dest, src in originals.items():
        require(payload(src) == payload(dest), f"payload changed: {dest}")
        print(dest.name, "SHA256 input", digest(src), "sealed", digest(dest), "payload", payload(dest))
    verify(app, bom)
    command("node", "scripts/verify_assets.mjs", mac / "pdfx")
    (out / "app.sha256").write_bytes(describe(app))
    dmg = out / (name + ".dmg")
    with tempfile.TemporaryDirectory(dir=out) as staging:
        command("ditto", app, Path(staging) / app.name)
        (Path(staging) / "Applications").symlink_to("/Applications")
        # macOS 27 deprecates hdiutil create and can fail after the copy.
        command("diskutil", "image", "create", "from", "--volumeName", name,
                "--format", "UDZO", staging, dmg)
    command("codesign", "--force", "--sign", "-", "--timestamp=none", dmg)
    command("codesign", "--verify", "--strict", "--verbose=2", dmg)
    command("hdiutil", "verify", dmg)
    print(dmg, dmg.stat().st_size, "bytes, SHA256", digest(dmg))


if __name__ == "__main__":
    require(len(sys.argv) == 2, "usage: package_macos.py NEW_EXTERNAL_DIRECTORY")
    package(Path(sys.argv[1]).resolve())
