"""Offline WK R2 replay. No activation, preferences, GPU settings or display changes."""
import argparse
import hashlib
import subprocess
import json
import os
import tempfile
from pathlib import Path

from native import Pipe, env, pixel_check
from protocol import (ROOT, wait_for_idle, build, collect, fixtures, fingerprints, save, setup, verify)
from check_r2 import lit_state, check_diag, check_endurance, check_crops, read


def run_long(out, lit=False):
    for i in range(3):
        name=f'endurance-long-{i}'
        x=collect(out,name,'endurance','long',lit=lit)
        check_trace(out,name,x)
        check_endurance(x)
        assert not lit or lit_state(x), name


def check_trace(out, name, x):
    rows=(out/(name+'.trace')).read_text().splitlines()
    assert rows==[line for line in x['events'] if not line.startswith('SCROLLER ')]


def diagnostics(out):
    collect(out,'guards','guards','mixed')
    try:
        collect(out,'fault','fault','long')
    except AssertionError:
        x=json.loads((out/'fault.json').read_text())
        check_trace(out,'fault',x)
    check_diag(read(out))


def raster_hashes(out):
    """Compare actual worker outputs including right and bottom partial tiles."""
    verify(out)
    wait_for_idle()
    exe=out/'pdfx-pdf-worker'
    records=[]
    with subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env(out.parent)) as worker:
        try:
            pipe=Pipe(worker)
            pipe.epoch=1
            pdf=(out.parent/'samples/angles.pdf').read_bytes()
            pages=pipe.call({'Open':dict(size=len(pdf))},pdf)[0]['Opened']['pages']
            assert [p['pdfRotate'] for p in pages]==[0,90,180,270]
            for page in pages:
                w,h=page['width'],page['height']
                n=page['pageIndex']
                for zoom in (1.5,4):
                    full=[round(v*4/3*zoom*2) for v in [w,h]]
                    corner=[(v-1)//1024*1024 for v in full]
                    for origin in ([0,0],corner):
                        args=dict(pageIndex=n,viewRev=1,zoom=zoom,dpr=2,tileOrigin=origin)
                        info,rgba,_=pipe.call(dict(Render=args))
                        assert info['Rendered']['fullSize']==full
                        records.append([args,info,hashlib.sha256(rgba).hexdigest()])
                args=dict(pageIndex=n,bbox=[.5-180/w,.5-120/h,.5+180/w,.5+120/h],dpi=288)
                info,png,_=pipe.call(dict(Crop=args))
                pixel_check(png,page['pdfRotate'])
                records.append([args,info,hashlib.sha256(png).hexdigest()])
        finally:
            worker.stdin.close()
            worker.wait(timeout=5)
            assert worker.returncode==0
    verify(out)
    save(out/'raster.json',records)
    return records


def paired(old,new,lit=False):
    for i in range(3):
        for out in ((new,old) if i%2 else (old,new)):
            x=collect(out,f'crop-mixed-{i}','crop','mixed',lit=lit)
            assert not lit or lit_state(x), (out,i)
    assert raster_hashes(old)==raster_hashes(new)
    check_crops(read(old),False)
    check_crops(read(new),True)


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    parser=argparse.ArgumentParser(description=__doc__)
    choices=parser.add_mutually_exclusive_group()
    choices.add_argument('--short-only',action='store_true',help='Paired 3×20 crops, return trips and diagnostics')
    choices.add_argument('--long-only',action='store_true',help='Three 600 s 1000-page sweeps and diagnostics')
    parser.add_argument('--lit',action='store_true',help='Wait for an awake, unlocked display and require visible background WK')
    args=parser.parse_args()
    os.umask(0o077)
    os.environ.update(CARGO_NET_OFFLINE='true',npm_config_offline='true',npm_config_audit='false')
    os.environ.pop('CARGO_TARGET_DIR',None)
    (ROOT/'target').mkdir(exist_ok=True)
    d=Path(tempfile.mkdtemp(prefix='s2-r2-',dir=ROOT/'target'))
    print('Evidence',d,flush=True)
    fixtures(d/'samples')
    save(d/'before.json',fingerprints(d))
    setup(d)
    if not args.long_only:
        original=build(d,'r1')
    current=build(d,'revised')
    try:
        diagnostics(current)
        if not args.long_only:
            paired(original,current,args.lit)
        if not args.short_only:
            run_long(current,args.lit)
    finally:
        save(d/'after.json',fingerprints(d))
        verify(current)
