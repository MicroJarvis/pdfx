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


def lit_state(x):
    """Screen endpoints and observed WebKit visibility, never infer VSync."""
    start=next(events(x))[1]
    if not all(not state['locked'] and not state['asleep'] for state in x['screen']):
        return False
    if start[3]!='visible':
        return False
    if x['plan']=='crop':
        return all(r[-1]['visibility']=='visible' and not r[-1]['reduced']
                   for _,r in events(x) if r[0]!='done')
    # Navigation timestamps include initial visibility changes before open.
    for line in x['events']:
        if ' PROBE ' in line:
            t,kind,*values=json.loads(line.split(' PROBE ',1)[1])
            if t>=start[2] and kind=='visibility' and values[0]!='visible':
                return False
    return True


def check_endurance(x):
    assert x['sample']=='long' and x['plan']=='endurance'
    log=list(events(x))
    assert log[0][1][4:]==[1280,800,2,881,678,841/816,'1 / 1000']
    assert [r[3] for _,r in log[-3:-1]]==[2,1]
    j=journal(x)
    f=frames(x)
    print('journal', {k:v for k,v in j.items() if k!='pages'},j['pages'][0],j['pages'][-1])
    print('long', {k:f[k] for k in ('duration','points','pages','incomplete','skipped','unready','stale',
                                   'longestReadyGap','growth','load')},f['peak']['footprint'])
    assert not any(j[k] for k in ('pending','unpainted','mismatched','cancelled','rejected','timeouts'))
    assert j['views']==[1] and f['pages']==184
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
    smooth=0
    for i in range(3):
        x=records[f'crop-mixed-{i}']
        data=detail(x)
        log=list(events(x))
        assert not x['rc'] and not x['errors'] and log[-1][1]==['done']
        assert log[0][1][4:10]==[1280,800,2,881,678,841/816]
        assert data['stats']['missing'][-1]==0 and len(x['actions'])==84
        assert [r[0] for _,r in log]==['cold']+['crop']*20+['prime']+['warm']*20+['next','back']*21+['done']
        returns=[r for _,r in log if r[0]=='back']
        assert len(returns)==21 and [r[3] for _,r in log if r[0]=='next']==[2]*21
        for (_,forward),(_,r) in zip(log[42:-1:2],log[43:-1:2]):
            assert forward[2]<=r[1]<=r[5]<=r[2] and r[3]==1
            assert int(r[6])>0 and forward[6]==r[6]==returns[0][6]
            l,t,bx,by,x0,y0,w,h=r[7]
            assert [w,h]==[881,678]
            assert max(l,x0)<min(bx,x0+w) and max(t,y0)<min(by,y0+h)
        turns=[r[2]-r[1] for r in returns[1:]]
        times.extend(turns)
        crop=[r[2]-r[1] for _,r in log if r[0]=='crop']
        warm=[r[2]-r[1] for _,r in log if r[0]=='warm']
        assert len(warm)==len(crop)==20
        lit=lit_state(x)
        smooth+=int(lit)
        print(i, 'lit' if lit else 'restricted', stats(turns),stats(crop),stats(warm),
              'peak',peak(x['memory'])['footprint'],data['peak']['footprint'],
              'cropPeak',data['throughCrop']['footprint'],'load',data['load'])
        if enforce:
            assert stats(turns)[3]<=300 and stats(crop)[3]<=300 and stats(warm)[3]<=100
            assert data['peak']['footprint']<=768
    print('combined',stats(times),'lit smooth',smooth)
    return smooth


def check_diag(records):
    g=records['guards']
    log=list(events(g))
    assert g['rc']==0 and log[-1][1]==['done']
    assert log[-2][1][0]=='guards' and len(set(log[-2][1][1]))==13
    print('guards',log[-2][1][1])
    check_fault(records['fault'])


def check_history(root):
    old=read(root/'r1-original.jsonl.gz')
    for i in range(3):
        x=old[f'crop-mixed-{i}']
        assert x['rc']==1 and list(events(x))[-1][1][:2]==['failure','Error: offscreen return mark']
    for path in sorted([*root.glob('*-failed.jsonl.gz'), *root.glob('extra-*.jsonl.gz')]):
        records=read(path)
        x,=[v for k,v in records.items() if k.startswith('endurance-long-')]
        j=journal(x)
        assert x['plan']=='endurance' and not x['errors']
        if x['rc']:
            log=list(events(x))
            assert log[-1][1][:2]==['failure','Error: persistent blank'] and j['timeouts']==1
            n=0
            for _,row in log:
                if row[0]=='frames':
                    n+=len(row[2])
                    assert n==row[1]
            assert log[-2][0] <= log[-1][0] and log[-2][1][:2]==['frames',n]
            assert not log[-2][1][2][-1][4]
        else:
            frames(x)
            assert j['cancelled'] or j['unpainted']
        print('retained FAIL',path.name,{k:v for k,v in j.items() if k!='pages'})


def check_pair(old,new):
    assert len(old['raster'])==20 and old['raster']==new['raster']
    for r in (old,new):
        print(r['identity'])
    return check_crops(old,False),check_crops(new,True)


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    root=Path(sys.argv[1])
    archived=not (root/'revised').is_dir()
    def group(name):
        return read(root/(name+'.jsonl.gz') if archived else root/name)
    assert json.loads((root/'before.json').read_text())==json.loads((root/'after.json').read_text())
    new=group('revised')
    if archived:
        rejected=group('rejected-return')
        assert rejected['identity']==new['identity']
        check_diag(rejected)
        check_crops(rejected,False)
        failed=[r[2]-r[1] for _,r in events(rejected['crop-mixed-2']) if r[0]=='back'][1:]
        assert stats(failed)[3]>300
        print('retained FAIL: locked returns',stats(failed))
    else:
        check_diag(new)
    if archived or (root/'r1').is_dir():
        old=group('r1')
        check_pair(old,new)
    if archived:
        assert group('rejected-control')['identity']==old['identity']
        assert group('rejected-control')['raster']==rejected['raster']==new['raster']
        check_history(root)
        for path in sorted(root.glob('earlier-*.jsonl.gz')):
            trial=read(path)
            print(path.name)
            x,=[v for k,v in trial.items() if k.startswith('endurance-long-')]
            check_endurance(x)
        prior=group('yield-lit-revised')
        assert prior['identity']==group('yield')['identity']
        assert check_pair(group('yield-lit-r1'),prior)==(3,3)
        a,b=group('lit-r1'),group('lit-revised')
        assert a['identity']==old['identity'] and b['identity']==new['identity']
        assert check_pair(a,b)==(3,3)
        restricted=set()
        for path in root.glob('extra-*.jsonl.gz'):
            records=read(path)
            if records['identity']==new['identity']:
                x,=[v for k,v in records.items() if k.startswith('endurance-long-')]
                assert x['screen'][0]['locked'] and next(events(x))[1][3]=='hidden', path.name
                restricted.add(path.name)
        assert restricted=={f'extra-r2-series{i}-{j}.jsonl.gz' for i,j in [(6,0),(7,0),(8,2)]}
    if archived or any(k.startswith('endurance-long-') for k in new):
        for i in range(3):
            trial=group('round'+str(i)) if archived else new
            assert trial['identity']==new['identity']
            x=trial['endurance-long-'+str(i)]
            check_endurance(x)
            if archived:
                assert lit_state(x)
