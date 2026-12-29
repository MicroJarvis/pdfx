"""Run at the repository root. Fresh private release shells and per-run logs."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time

from run import (BASE, ROOT, LIB, compiler_count, fixtures, fingerprints, identities,
                 screen, sha, now, save, setup, wk)
from prepare import diagnostic
from native import bench

R1='d497e95af80ea4b52efe97b278784036d6c1c784'
FIRST='e0b617f2d2057025c4a17475e9134bb66a5e6705'
SETS=('mixed','long','scan')
VERSIONS=('base','first','revised')


def export(d, version):
    if version=='revised':
        return ROOT
    dest=d/('export-'+version)
    dest.mkdir()
    ref={'base':BASE,'first':FIRST,'r1':R1}[version]
    with subprocess.Popen(['git','archive',ref,'Cargo.toml','Cargo.lock','contracts',
                            'crates','src-tauri','src','package.json','package-lock.json','tsconfig.json',
                            'index.html','tests/reader-trace.js','tests/zotero-smoke.js'],stdout=subprocess.PIPE) as proc:
        subprocess.run(['tar','-x','-C',dest],stdin=proc.stdout,check=True)
        assert proc.wait()==0
    return dest


def build(d,version):
    src=export(d,version)
    out=d/version
    out.mkdir()
    try:
        os.chdir(src)
        subprocess.run(['npm','ci','--no-fund'],check=True)
        subprocess.run(['npm','run','tauri','--','build','--no-bundle'],check=True)
        subprocess.run(['cargo','build','--release','--locked','-p','pdfx-pdf-worker'],check=True)
        for binary in ['pdfx','pdfx-pdf-worker']:
            shutil.copy2(Path('target/release')/binary,out/binary)
        diagnostic(out,audit=True)
        save(out/'identity.json',identities(out))
    finally:
        os.chdir(ROOT)
    return out


def desktop_state():
    status=screen()
    status['modeHz']=float(subprocess.check_output(['osascript','-l','JavaScript','-e', '''
        ObjC.import("CoreGraphics");
        $.CGDisplayModeGetRefreshRate($.CGDisplayCopyDisplayMode($.CGMainDisplayID()))''']))
    if status['locked'] or status['asleep'] or status['dpr']!=2 or status['modeHz']!=60:
        raise RuntimeError(status)
    return status


def verify(out):
    d=out.parent
    assert identities(out)==json.loads((out/'identity.json').read_text())
    assert fingerprints(d)==json.loads((d/'before.json').read_text())


def collect(out,key,plan,sample,visible=False,*,lit=False):
    file=out/(key+'.json')
    assert not file.exists()
    verify(out)
    wait_for_idle(30 if plan in ("endurance","desktop") else 0,lit=lit)
    state=desktop_state if visible else screen
    initial=state()
    if lit and (initial['locked'] or initial['asleep']):
        raise RuntimeError('Display changed before launch')
    print('Starting',out.name,key,initial,flush=True)
    rc,load=observe(lambda: wk(out,key,plan,sample,visible=visible),out)
    record=json.loads(file.read_text())
    record.update(screen=[initial,state()],load=load,sample=sample,plan=plan)
    file.write_text(json.dumps(record,separators=(',',':')))
    assert rc==0 and not record['errors'] and '["done"]' in record['events'][-1],file
    return record


def wait_for_idle(quiet=0,*,lit=False):
    deadline=time.monotonic()+900
    # A brief gap between compiler processes is not an idle baseline.
    # Do not pause, restart or truncate a sweep after its clock starts.
    since=time.monotonic()
    while True:
        status=screen() if lit else None
        if compiler_count() or (status and (status['locked'] or status['asleep'])):
            since=time.monotonic()
        elif time.monotonic()-since>=quiet:
            return
        if time.monotonic()>deadline:
            raise RuntimeError('No idle launch window' + (' with an awake, unlocked display' if lit else ''))
        time.sleep(1)


def observe(run,out):
    done=threading.Event()
    load=[]
    def watch():
        while not done.is_set():
            load.append([now(),compiler_count(),os.getloadavg()[0]])
            done.wait(2)
    watcher=threading.Thread(target=watch)
    watcher.start()
    try:
        rc=run()
    finally:
        done.set()
        watcher.join()
        verify(out)
    return rc,load


def chrome_endurance(out):
    verify(out)
    wait_for_idle()
    start=screen()
    _,load=observe(lambda: subprocess.run(
        ['node','tests/perf/chrome.mjs',out,'--endurance'],check=True),out)
    save(out/'chromeSystem.json',dict(start=start,end=screen(),load=load))


def comparison(outputs):
    # Rotate the start version, never discard slow samples or pool versions.
    for i in range(3):
        for plan,sample in [('crop','mixed'),('turn','long'),('turn','scan'),('turn','ten')]:
            for out in outputs[i:]+outputs[:i]:
                collect(out,f'{plan}-{sample}-{i}',plan,sample)
    for i in range(20):
        for out in outputs[i%3:]+outputs[:i%3]:
            collect(out,f'mixed-{i:02}','cold','mixed,mixed')


def endurance(out,visible=False):
    plan='desktop' if visible else 'endurance'
    for i in range(3):
        for sample in ('scan','mixed','long'):
            collect(out,f'{plan}-{sample}-{i}',plan,sample,visible)


def supplements(out):
    collect(out,'tabs','tabs','mixed,long,scan'+',mixed'*12)
    for sample in ['paper','long','scan','ten']:
        for i in range(20):
            collect(out,f'{sample}-{i:02}','cold',sample+','+sample)
    bench(out)
    for flags in ([],['--mock']):
        subprocess.run(['node','tests/perf/chrome.mjs',out,*flags],check=True)
    verify(out)


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--desktop',action='store_true',help='Dedicated visible fixed 60 Hz desktop with independent recorder')
    parser.add_argument('--compare',action='store_true',help='Also build and run the three-version protocol')
    parser.add_argument('--short-only',action='store_true',help='Omit the nine 600 s runs')
    parser.add_argument('--chrome-long',action='store_true',help='Also run 9 separate 600 s headless viewport trials')
    parser.add_argument('--worker-long',action='store_true',help='Run 9 separate 600 s release worker sweeps')
    args=parser.parse_args()
    if args.short_only and (not args.compare or args.desktop or args.chrome_long or args.worker_long):
        parser.error('--short-only requires --compare and no long run options')
    if args.desktop:
        desktop_state()
    os.umask(0o077)
    os.environ.update(CARGO_NET_OFFLINE='true',npm_config_offline='true',npm_config_audit='false')
    os.environ.pop('CARGO_TARGET_DIR',None)
    (ROOT/'target').mkdir(exist_ok=True)
    d=Path(tempfile.mkdtemp(prefix='s2-protocol-',dir=ROOT/'target'))
    print('Evidence',d,flush=True)
    fixtures(d/'samples')
    save(d/'before.json',fingerprints(d))
    setup(d)
    save(d/'machine.json',dict(pdfium=sha(d/'home'/LIB),cpu=subprocess.check_output(
        ['sysctl','machdep.cpu.brand_string','hw.model','hw.memsize'],text=True),
        os=subprocess.check_output(['sw_vers'],text=True),screen=screen()))
    outputs=[build(d,v) for v in (VERSIONS if args.compare else ['revised'])]
    if args.compare:
        comparison(outputs)
    if not args.short_only:
        endurance(outputs[-1],args.desktop)
    if args.compare:
        supplements(outputs[-1])
    if args.chrome_long:
        chrome_endurance(outputs[-1])
    if args.worker_long:
        from worker_long import run
        run(outputs[-1])
    save(d/'after.json',fingerprints(d))
    for out in outputs:
        verify(out)
