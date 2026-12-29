"""Isolated release worker control. No DOM, presentation or simulated FPS."""
import json
import math
import subprocess
import threading
import time
from statistics import median
from summary import stats, MIB

ZOOM=841/816
PAGE=1056*ZOOM
FULL=[1682,round(2*PAGE)]


def viewport(y,height):
    step=PAGE+20
    first=int(y//step)
    visible=set()
    for n in range(first,first+2):
        top=n*step+20
        for v in range(0,FULL[1],1024):
            if top+PAGE*v/FULL[1]>=y+height or top+PAGE*min(v+1024,FULL[1])/FULL[1]<=y:
                continue
            for u in (0,1024):
                visible.add((n,u,v))
    return visible


def sweep(out,key,name):
    from native import Pipe
    from measure import env, now, sample
    path=out/(key+'.json')
    assert not path.exists()
    exe=out/'pdfx-pdf-worker'
    source=(out.parent/'samples'/(name+'.pdf')).read_bytes()
    height=662 if name=='scan' else 678
    log=dict(name=name,height=height,memory=[],steps=[],calls=[],errors=[],start=now())
    p=subprocess.Popen([exe],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env(out.parent))
    log['pid']=p.pid
    def collect():
        tick=log['start']
        try:
            while p.poll() is None:
                t=now()
                row=sample(p.pid,exe)
                log['memory'].append([t,now(),row])
                tick+=100
                time.sleep(max(0,(tick-now())/1000))
        except Exception as exc:
            log['errors'].append(str(exc))
    sampler=threading.Thread(target=collect)
    timeout=threading.Timer(720,p.kill)
    sampler.start()
    timeout.start()
    try:
        pipe=Pipe(p)
        reply,_,log['health']=pipe.call('Health')
        assert reply=='Ready'
        pipe.epoch=1
        reply,_,log['open']=pipe.call({'Open':dict(size=len(source))},source)
        assert len(reply['Opened']['pages'])==(1000 if name=='long' else 200)
        previous=set()
        start=log['sweep']=now()
        # Fixed 10 Hz demand trace. Request only tiles entering the viewport.
        for tick in range(6001):
            due=start+tick*100
            time.sleep(max(0,(due-now())/1000))
            y=math.floor(min(tick,6000-tick)*height/10+0.5)
            before=now()
            current=viewport(y,height)
            for n,u,v in sorted(current-previous):
                args=dict(pageIndex=n,viewRev=1,zoom=ZOOM,dpr=2,tileOrigin=[u,v])
                response,pixels,(begin,end)=pipe.call(dict(Render=args))
                tile=response['Rendered']
                w,h=min(1024,FULL[0]-u),min(1024,FULL[1]-v)
                assert tile==dict(pageIndex=n,viewRev=1,fullSize=FULL,tileOrigin=[u,v],width=w,height=h)
                assert len(pixels)==w*h*4
                marker=None
                if not u:
                    pos=(h//2*w+841)*4
                    marker=pixels[pos:pos+4].hex()
                    assert marker==('00ff00ff' if n%2 else 'ff00ffff'),marker
                log['calls'].append([tick,n,u,v,begin,end,len(pixels),marker])
            previous=current
            log['steps'].append([y,before,now()])
        log['stop']=now()
    except Exception as exc:
        log['errors'].append(repr(exc))
        raise
    finally:
        p.stdin.close()
        try:
            p.wait(timeout=4)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
        timeout.cancel()
        sampler.join()
        log['rc']=p.returncode
        path.write_text(json.dumps(log,separators=(',',':')))
    return log


def analyze(x):
    assert x['rc']==0 and not x['errors'] and len(x['steps'])==6001
    start=x['sweep']
    assert x['stop']-start>=600000
    height=x['height']
    calls=iter(x['calls'])
    previous=set()
    lag=[]
    for tick,(y,begin,end) in enumerate(x['steps']):
        assert y==math.floor(min(tick,6000-tick)*height/10+0.5)
        current=viewport(y,height)
        assert current and begin<=end
        for n,u,v in sorted(current-previous):
            i,page,left,top,t,s,size,marker=next(calls)
            assert (i,page,left,top)==(tick,n,u,v) and begin<=t<=s<=end
            assert size==min(1024,FULL[0]-u)*min(1024,FULL[1]-v)*4
            if not u:
                assert marker==('00ff00ff' if n%2 else 'ff00ffff')
        previous=current
        lag.append(end-start-tick*100)
    assert next(calls,None) is None
    rows=[(t,row[str(x['pid'])]) for t,_,row in x['memory'] if start<=t<start+600000]
    assert all(v[0]=='pdfx-pdf-worker' for _,v in rows)
    assert len({v[4] for _,v in rows})==1
    first=median(v[2]/MIB for t,v in rows if t<start+60000)
    last=median(v[2]/MIB for t,v in rows if t>=start+540000)
    return dict(points=len(rows),duration=x['stop']-start,
                intervals=stats([b-a for (a,_),(b,_) in zip(rows,rows[1:])]),
                footprint=max(v[2] for _,v in rows)/MIB,rss=max(v[1] for _,v in rows)/MIB,
                growth=last-first,first=first,last=last,fd=max(v[3] for _,v in rows),
                lag=stats(lag),render=stats([r[5]-r[4] for r in x['calls']]))


def run(out):
    from protocol import wait_for_idle, verify, observe
    for i in range(3):
        for name in ('scan','mixed','long'):
            key=f'worker-{name}-{i}'
            verify(out)
            wait_for_idle()
            print('Starting',key,flush=True)
            log,load=observe(lambda:sweep(out,key,name),out)
            log['load']=load
            (out/(key+'.json')).write_text(json.dumps(log,separators=(',',':')))
            print(key,analyze(json.loads((out/(key+'.json')).read_text())),flush=True)
