"""Offline replay of R2 evidence. Run without -O at repository root."""
import json
from pathlib import Path
import sys
from review import detail, events, frames, peak, read, stats


def journal(x):
    entries = {}
    reused = 0
    native = {name: {} for name in ('QUEUE', 'ACQUIRED', 'PIPE')}
    for line in x['events']:
        if line.startswith('PERF ') and ' TRACE ' in line:
            seq, t, kind, key, *values = json.loads(line.split(' TRACE ', 1)[1])
            assert seq not in entries
            entries[seq] = (t, kind, key, values)
        elif line.split()[0] in native:
            kind, key, *values = line.split()
            assert key not in native[kind]
            native[kind][key] = list(map(int, values))
    assert entries and sorted(entries) == list(range(1, len(entries)+1))
    requests, replies, painted, cancelled, failed = {}, {}, {}, set(), set()
    for seq in sorted(entries):
        t, kind, key, values = entries[seq]
        if kind == 'request':
            assert key not in requests and 1 <= values[0] <= 1000
            requests[key] = (t, values)
            continue
        assert key in requests and t >= requests[key][0]
        if kind == 'cancel':
            cancelled.add(key)
        elif kind == 'reject':
            failed.add(key)
        elif kind == 'reply':
            if values[0] == 'render_page':
                assert key not in replies
                replies[key] = (t, values[1])
            else:
                assert values[0] == 'cancel_stream' and key in cancelled
        elif kind == 'paint':
            assert key not in painted and key in replies and t >= replies[key][0]
            page, left, top, generation, current, w, h, *reuse = values
            assert reuse in ([],[0],[1])
            reused += sum(reuse)
            assert [page, left, top, generation] == requests[key][1][:4] and generation == current
            queue, elapsed, size = native['PIPE'][key]
            assert [queue] == native['ACQUIRED'][key] and elapsed >= queue
            assert replies[key][1] > size == 4*w*h > 0
            painted[key] = t
        else:
            raise ValueError(kind)
    keys = set(requests)
    return dict(reused=reused, requests=len(keys), queued=len(native['QUEUE']), acquired=len(native['ACQUIRED']),
                worker=len(native['PIPE']), replies=len(replies), paints=len(painted),
                cancelled=len(cancelled), rejected=len(failed), pending=len(keys-replies.keys()),
                unpainted=len(keys-painted.keys()), mismatched=sum(len(keys ^ set(v)) for v in native.values()),
                timeouts=sum('persistent blank' in line for line in x['events']),
                views=sorted({v[1][3] for v in requests.values()}),
                pages=sorted({v[1][0] for v in requests.values()}))


def check_endurance(x):
    assert x['sample']=='long' and x['plan']=='endurance'
    j=journal(x)
    f=frames(x)
    print('journal', {k:v for k,v in j.items() if k!='pages'},j['pages'][0],j['pages'][-1])
    print('long', {k:f[k] for k in ('duration','points','pages','incomplete','skipped','unready','stale',
                                   'longestReadyGap','growth','load')},f['peak']['footprint'])
    assert not any(j[k] for k in ('pending','unpainted','mismatched','cancelled','rejected','timeouts'))
    assert f['points']>=5990 and not f['missing'] and not f['incomplete'] and not f['skipped']
    assert j['pages'] == list(range(1,j['pages'][-1]+1)) and j['pages'][-1]>=f['pages']
    assert f['peak']['footprint']<=1280 and f['growth']<=64


def check_fault(x):
    log=list(events(x))
    assert x['plan']=='fault' and x['rc']==1 and not x['errors']
    assert len(log)>=2
    _,batch=log[-2]
    assert batch[:2]==['frames',37] and len(batch[2])==37 and not batch[2][-1][4]
    assert log[-1][1][:2]==['failure','Error: persistent blank']
    j=journal(x)
    assert j['timeouts']==1 and j['paints']>0
    print('injected',batch[2][-1],j)


def check_crops(records, enforce):
    times=[]
    for i in range(3):
        x=records[f'crop-mixed-{i}']
        data=detail(x)
        log=list(events(x))
        assert not x['rc'] and not x['errors'] and log[-1][1]==['done']
        assert log[0][1][4:10]==[1280,800,2,881,678,841/816]
        assert data['stats']['missing'][-1]==0 and len(x['actions'])==84
        returns=[r for _,r in log if r[0]=='back']
        assert len(returns)==21 and [r[3] for _,r in log if r[0]=='next']==[2]*21
        for r in returns:
            assert r[3]==1 and r[1]<=r[5]<=r[2] and r[6]==returns[0][6]
            l,t,bx,by,x0,y0,w,h=r[7]
            assert max(l,x0)<min(bx,x0+w) and max(t,y0)<min(by,y0+h)
        turns=[r[2]-r[1] for r in returns[1:]]
        times.extend(turns)
        crop=[r[2]-r[1] for _,r in log if r[0]=='crop']
        warm=[r[2]-r[1] for _,r in log if r[0]=='warm']
        assert len(warm)==len(crop)==20
        status=log[0][1][3]
        states={r[-1]['visibility'] for _,r in log[:-1]}
        lit=status=='visible' and states=={'visible'} and all(not s['locked'] and not s['asleep'] for s in x['screen'])
        print(i, 'lit' if lit else 'restricted', stats(turns),stats(crop),stats(warm),
              'peak',peak(x['memory'])['footprint'],data['peak']['footprint'],
              'cropPeak',data['throughCrop']['footprint'],'load',data['load'])
        if enforce:
            assert stats(turns)[3]<=300 and stats(crop)[3]<=300 and data['peak']['footprint']<=768
    print('combined',stats(times))


def check_diag(records):
    g=records['guards']
    log=list(events(g))
    assert g['rc']==0 and log[-1][1]==['done']
    assert log[-2][1][0]=='guards' and len(set(log[-2][1][1]))==13
    print('guards',log[-2][1][1])
    check_fault(records['fault'])


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    root=Path(sys.argv[1])
    def group(name):
        return read(root/name if (root/name).is_dir() else root/(name+'.jsonl.gz'))
    assert json.loads((root/'before.json').read_text())==json.loads((root/'after.json').read_text())
    old,new=group('r1'),group('revised')
    assert len(old["raster"])==20 and old["raster"]==new["raster"]
    for r in (old,new):
        print(r['identity'])
        check_crops(r, r is new)
    check_diag(new)
    for i in range(3):
        trial=group('round'+str(i)) if not (root/'revised').is_dir() else new
        assert trial['identity']==new['identity']
        check_endurance(trial['endurance-long-'+str(i)])
