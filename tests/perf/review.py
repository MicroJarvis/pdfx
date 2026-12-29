"""Recompute the follow-up evidence. No network, display, PDF or native libraries needed."""
import argparse
from collections import defaultdict
import csv
import gzip
import hashlib
import json
import math
from pathlib import Path
from statistics import median
from summary import MIB, stats, summarize

ROLES={'pdfx','GPU','Networking','WebContent','worker'}


def archive(folder, target):
    # One JSONL entry per file. Retain stamps, rejected attempts, per-PID samples
    # and WebKit/Rust event streams without quantizing or downsampling.
    with target.open('xb') as f, gzip.GzipFile(filename='',mode='wb',fileobj=f,mtime=0) as stream:
        for p in sorted(folder.glob('*.json')):
            entry=json.dumps([p.stem,json.loads(p.read_text())],separators=(',',':'))
            stream.write(entry.encode()+bytes([10]))


def read(path):
    if path.is_dir():
        return {p.stem:json.loads(p.read_text()) for p in sorted(path.glob('*.json'))}
    with gzip.open(path,'rt') as f:
        records=dict(json.loads(line) for line in f)
    # Archived 600 s runs are grouped by engine and round. Reject missing,
    # corrupt or duplicate groups instead of silently analyzing partial data.
    for name,digest in records.pop('seriesFiles',{}).items():
        assert Path(name).name==name and name.endswith('.jsonl.gz')
        part=path.parent/name
        assert hashlib.sha256(part.read_bytes()).hexdigest()==digest
        with gzip.open(part,'rt') as stream:
            for line in stream:
                key,value=json.loads(line)
                assert key not in records
                records[key]=value
    return records


def events(x):
    for s in x['events']:
        if s.startswith('PERF ') and ' ["' in s:
            _,stamp,data=s.split(' ',2)
            yield float(stamp),json.loads(data)


def total(row,i=2):
    return sum(v[i] for v in row.values())/MIB


def peak(rows):
    t,end,values=max(rows,key=lambda row: total(row[2]))
    return dict(t=t,span=end-t,footprint=total(values),rss=total(values,1),pids=values)


def ready_interval(samples):
    """Longest start-to-start interval between two successful checks, in ms."""
    successes=[i for i,r in enumerate(samples) if r[4]]
    assert len(successes)>=2
    gap,i,j=max((samples[b][0]-samples[a][0],a,b) for a,b in zip(successes,successes[1:]))
    a,b=samples[i],samples[j]
    work=sum(r[5] for r in samples[i:j])
    gaps=[samples[k+1][0]-samples[k][0]-samples[k][5] for k in range(i,j)]
    return dict(start=a[0],end=b[0],ms=gap,probeMs=work,betweenMs=gap-work,
                maxBetweenMs=max(gaps),completionGapMs=gap+b[5]-a[5],
                failed=j-i-1,wrongNav=sum(r[2]!=r[3] for r in samples[i+1:j]),
                timeline=samples[i:j+1])


def frames(x,recording=None):
    log=list(events(x))
    assert x['rc']==0 and not x['errors'] and log[-1][1]==['done']
    _,cold=log[0]
    assert cold[0]=='cold' and cold[4:7]==[1280,800,2]
    start,stop=[stamp for stamp,r in log if r[0] in ('scroll-start','scroll-end')]
    assert stop-start>=599900 and [r[0] for _,r in log[-3:]]==['next','back','done']
    rows=[row for row in x['memory'] if start<=row[0]<stop]
    values=[total(v) for t,_,v in rows if t<start+60000]
    end=[total(v) for t,_,v in rows if t>=stop-60000]
    missing=sum(not ROLES.issubset(p[0] for p in v.values()) for _,_,v in rows)
    samples=[]
    for _,r in log:
        if r[0]=='frames':
            samples.extend(r[2])
            assert len(samples)==r[1]
    assert samples[-1][0]>=600000 and samples[-1][1]==0
    height,z=cold[8:10]
    ok_pages=set()
    bad=stale=0
    for elapsed,y,n,actual,ok,_ in samples:
        assert y==math.floor((300000-abs(min(600000,elapsed)-300000))*height/1000+0.5)
        assert n==math.ceil((y+height/2-10)/(1056*z+20))
        stale+=n!=actual
        if ok:
            assert actual==n
            ok_pages.add(n)
        else:
            bad+=1
    intended=set(range(1,math.ceil((300*height+height/2-10)/(1056*z+20))+1))
    seen=set(r[2] for r in samples)
    incomplete=sorted(seen-ok_pages)
    skipped=sorted(intended-seen)
    times=[r[0] for r in rows]
    gaps=stats([b-a for a,b in zip(times,times[1:])])
    window=ready_interval(samples)
    # Relative to native receipt of scroll-start. No compositor timestamps.
    def inside(t):
        return window['start']<=t-start<=window['end']
    points=[t for t in times if inside(t)]
    window['pidSamples']=len(points)
    window['maxPidIntervalMs']=max((b-a for a,b in zip(points,points[1:])),default=None)
    window['load']=[[t-start,n,avg] for t,n,avg in x['load'] if inside(t)]
    out=dict(duration=stop-start,points=len(rows),gaps=gaps,missing=missing,peak=peak(x['memory']),
             rssMax=max(total(v,1) for _,_,v in x['memory']),first60=median(values),last60=median(end),
             growth=median(end)-median(values),checks=len(samples),stale=stale,unready=bad,
             longestReadyGap=window["ms"],readyInterval=window,pages=len(ok_pages),incomplete=incomplete,skipped=skipped,
             driverGap=stats([b[0]-a[0] for a,b in zip(samples,samples[1:])]),
             probe=stats([r[5] for r in samples]),
             load=[sum(n>0 for _,n,_ in x['load']),len(x['load'])],display=None)
    if recording:
        assert x['plan']=='desktop' and cold[3]=='visible'
        assert all(not s['locked'] and not s['asleep'] and s['modeHz']==60 for s in x['screen'])
        out['display']=presentation(recording,samples)
    return out


def presentation(path,samples):
    # Independent recorder: one row per 60 Hz exposure, including repeats and
    # unready stripes. t_ms is relative to the calibrated start of the sweep.
    buckets=[0]*600
    last_t=last_id=last_y=last_good=None
    intervals=[]
    with path.open() as file:
        for row in csv.DictReader(file):
            t=float(row['t_ms'])
            i=int(row['id'])
            assert math.isfinite(t) and 0<=t<600000 and 0<=i<=len(samples) and int(row['mod31'])==i%31
            assert t<=25 if last_t is None else 0<t-last_t<=25
            last_t=t
            if not i:
                continue
            assert last_id is None or i>=last_id
            last_id=i
            _,y,n,actual,ok,_=samples[i-1]
            assert ok and n==actual and y==int(row['scroll_y']) and int(row['page'])==n
            if y==last_y:
                continue
            if last_good is not None:
                intervals.append(t-last_good)
            buckets[int(t//1000)]+=1
            last_y,last_good=y,t
    assert last_t is not None and last_t>=599975 and intervals
    return dict(fps=stats(buckets),interval=stats(intervals),lost=36000-sum(buckets),seconds=buckets)


def action_rows(x):
    probes=iter(x['actions'])
    for stamp,r in events(x):
        if r[0]=='done':
            continue
        tag,t,end,values=next(probes)
        assert tag==stamp and t>=stamp and end>=t and str(x['pid']) in values
        yield r,t,end,values,t-stamp
    assert next(probes,None) is None


def detail(x):
    g=defaultdict(list)
    native={}
    for s in x['events']:
        if s.startswith('PIPE '):
            _,key,queue,full,size=s.split()
            assert key not in native
            native[key]=(int(queue)/1000,int(full)/1000,int(size))
    steps=set()
    returns=0
    peak_rows=list(x['memory'])
    marked=x['plan']=='crop'
    for r,t,end,values,lag in action_rows(x):
        kind=r[0]
        peak_rows.append([t,end,values])
        g['lag'].append(lag)
        g['pidSpan'].append(end-t)
        g[kind+'FP'].append(total(values))
        g['missing'].append(int(not ROLES.issubset(v[0] for v in values.values())))
        a=r[-1]
        steps.add(a['step'])
        if kind=='back' and marked:
            assert r[3]==1
            if returns:
                g['returnPaints'].append(sum(r[1]<=p[0]<=r[2] for p in a['paints']))
                g['returnPackets'].append(sum(r[1]<=c[2]<=r[2] for c in a['calls']))
            returns+=1
        if kind=='crop':
            g['throughDecode'].append(r[4]-r[1])
            g['pixelCheck'].append(r[2]-r[4])
        g['canvasMiB'].append(a['bytes']/MIB)
        for b,e,w,h in a['paints']:
            g['putImageData'].append(e-b)
        for cmd,key,b,e,size in a['calls']:
            if cmd=='cancel_stream':
                g['cancel'].append(e-b)
                continue
            g[cmd].append(e-b)
            if key not in native:
                g['noPipeCompletion'].append(e-b)
                continue
            queue,full,data=native[key]
            g[cmd+'Queue'].append(queue)
            g[cmd+'Worker'].append(full-queue)
            g[cmd+'Residual'].append(e-b-full)
            g[cmd+'Bytes'].append(data)
            if cmd=='crop_region':
                assert size>data>0 and kind=='crop'
                g['postIPC'].append(r[4]-e)
    if marked:
        assert returns==21 and len(g['crop_regionBytes'])==20
    if marked:
        last=max(t for t,r in events(x) if r[0]=='crop')
        through=peak([r for r in x['memory'] if r[0]<=last]+
                     [[t,e,v] for r,t,e,v,_ in action_rows(x) if r[0] in ('cold','crop')])
    else:
        through=None
    return dict(peak=peak(peak_rows),throughCrop=through,timers=sorted(steps),load=[sum(n>0 for _,n,_ in x['load']),len(x['load'])],
                stats={k:stats(v) for k,v in g.items()})


def report(records,recordings=None):
    long={}
    short={}
    extra={}
    worker={}
    blocked=[]
    for name,x in records.items():
        if name.startswith(('endurance-','desktop-')):
            if x['rc'] or x.get('errors'):
                blocked.append(name)
                long[name]=dict(rc=x['rc'],errors=x.get('errors'),last=x['events'][-1:],
                                peak=peak(x['memory']) if x['memory'] else None)
                continue
            long[name]=frames(x,recordings/(name+'.csv') if recordings else None)
        elif name.startswith('worker-'):
            from worker_long import analyze
            worker[name]=analyze(x)
        elif name.startswith(('turn-','crop-')):
            extra[name]=detail(x)
            short[name]=x
        elif name!='identity':
            short[name]=x
    base=summarize(short)
    base['failed'].extend(blocked)
    base.update(extra=extra,endurance=long,worker=worker)
    return base


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source',type=Path)
    parser.add_argument('--recordings',type=Path)
    options=parser.parse_args()
    result=report(read(options.source),options.recordings)
    print(json.dumps(result,indent=2))
    raise SystemExit(bool(result['failed']))
