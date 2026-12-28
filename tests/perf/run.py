"""Offline macOS stress runner. Run at repo root with Python 3.11+."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import threading

from prepare import ROOT, fixtures, diagnostic, sha, LIB
from measure import setup, fingerprints, suite, now, wk
from native import bench
from summary import archive, summarize
from check import check

BASE = "300636185fd6a6f585a3db66a8a423d78d9d848f"


def save(path, data):
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False)+"\n")


def screen():
    return json.loads(subprocess.check_output(["osascript","-l","JavaScript","-e",'''
    ObjC.import("AppKit"); ObjC.import("CoreGraphics");
    const s=ObjC.deepUnwrap(ObjC.castRefToObject($.CGSessionCopyCurrentDictionary()));
    JSON.stringify({locked:s.CGSSessionScreenIsLocked ?? false,
      asleep:$.CGDisplayIsAsleep($.CGMainDisplayID()),dpr:$.NSScreen.mainScreen.backingScaleFactor,
      hzMax:Number($.NSScreen.mainScreen.maximumFramesPerSecond)})''']))


def build(out):
    out.mkdir()
    subprocess.run(['npm','ci','--no-fund'],check=True)
    subprocess.run(['npm','run','tauri','--','build','--no-bundle'],check=True)
    subprocess.run(['cargo','build','--release','--locked','-p','pdfx-pdf-worker'],check=True)
    for binary in ('pdfx','pdfx-pdf-worker'):
        shutil.copy2(Path('target/release')/binary,out/binary)
    diagnostic(out)


def identities(out):
    assert sha(out/'pdfx-pdf-worker')==sha(out/'wk/pdfx-pdf-worker')
    return {key:sha(out/key) for key in ('pdfx','pdfx-pdf-worker','wk/pdfx')}


def compiler_count():
    return sum(Path(s.strip()).name in ('rustc','clang','clang++','swift-frontend')
               for s in subprocess.check_output(['ps','-Ao','comm='],text=True).splitlines())


def measure(out):
    d=out.parent
    before=fingerprints(d)
    assert json.loads((d/'before.json').read_text())==before
    identity=identities(out)
    save(out/'identity.json',identity)
    for _ in range(90):
        if not compiler_count():
            break
        time.sleep(2)
    log=[]
    done=threading.Event()
    def observe():
        while not done.wait(2):
            log.append([now(),compiler_count(),os.getloadavg()[0]])
    watcher=threading.Thread(target=observe)
    start=screen()
    watcher.start()
    try:
        subprocess.run(['node','tests/perf/chrome.mjs',out],check=True)
        suite(out)
        bench(out)
        subprocess.run(['node','tests/perf/chrome.mjs',out,'--mock'],check=True)
        if out.name != 'base':
            wk(out, 'steady', 'steady', 'mixed')
    finally:
        done.set()
        watcher.join()
        save(out/'system.json',dict(start=start,end=screen(),load=log))
        after=fingerprints(d)
        save(out/'after.json',after)
        assert before==after and identities(out)==identity
    records=archive(out)
    result=summarize(records)
    save(d/(out.name+'-summary.json'),result)
    if not result["failed"]:
        check(records,baseline=out.name=="base")
    return result["failed"]


if __name__=="__main__":
    if not __debug__:
        raise SystemExit("Run without -O so all identity and pixel checks are active")
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--paired',action='store_true',help='also export and measure the fixed baseline')
    options=parser.parse_args()
    os.umask(0o077)
    os.environ.update(CARGO_NET_OFFLINE="true",npm_config_offline="true",npm_config_audit="false")
    os.environ.pop("CARGO_TARGET_DIR",None)
    (ROOT/'target').mkdir(exist_ok=True)
    d=Path(tempfile.mkdtemp(prefix="s2-",dir=ROOT/'target'))
    print("Evidence",d,flush=True)
    fixtures(d/'samples')
    save(d/'before.json',fingerprints(d))
    setup(d)
    save(d/'machine.json',dict(pdfium=sha(d/'home'/LIB),cpu=subprocess.check_output(
        ['sysctl','machdep.cpu.brand_string','hw.model','hw.memsize'],text=True),
        os=subprocess.check_output(['sw_vers'],text=True),screen=screen()))
    # Each export has its own production target and a second private instrumented target.
    sources={}
    if options.paired:
        base=d/'export'
        base.mkdir()
        with subprocess.Popen(['git','archive',BASE,'Cargo.toml','Cargo.lock','contracts',
                               'crates','src-tauri','src','package.json','package-lock.json','tsconfig.json',
                               'index.html','tests/reader-trace.js','tests/zotero-smoke.js'],stdout=subprocess.PIPE) as archive_process:
            subprocess.run(['tar','-x','-C',base],stdin=archive_process.stdout,check=True)
            assert archive_process.wait()==0
        shutil.copytree(ROOT/'tests/perf',base/'tests/perf')
        sources['base']=base
    sources['final']=ROOT
    for name,path in sources.items():
        os.chdir(path)
        build(d/name)
    errors=[]
    for name,path in sources.items():
        os.chdir(path)
        errors.extend(measure(d/name))
    os.chdir(ROOT)
    assert fingerprints(d)==json.loads((d/'before.json').read_text())
    if errors:
        raise SystemExit(f"Failed runs retained: {errors}")
    print("Evidence",d)
