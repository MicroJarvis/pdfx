"""Check sample completeness and cross-revision invariants. Does not certify desktop FPS."""
from pathlib import Path
import json
import sys
from review import read, report, events


def verify(records, revised=False, chrome_long=False, worker_long=False):
    result=report(records)
    assert not result['failed'],result['failed']
    identity=records['identity']
    assert set(identity)=={'pdfx','wk/pdfx','pdfx-pdf-worker'}
    groups=result['groups']
    assert all(groups['mixed'][key][0]==20 for key in ('launch','cold','hot'))
    assert groups['mixed']['digest'][0]==40
    for i in range(3):
        for label in ('crop-mixed','turn-long','turn-scan','turn-ten'):
            name=f'{label}-{i}'
            rec=records[name]
            data=result['extra'][name]
            assert rec['sample']==label.split('-')[1]
            assert all(state['dpr']==2 for state in rec['screen'])
            assert data['stats']['missing'][-1]==0
            height=662 if label=='turn-scan' else 678
            assert next(events(rec))[1][4:10]==[1280,800,2,881,height,841/816]
            log=[r for _,r in events(rec)]
            back=[r[3] for r in log if r[0]=='back']
            forward=[r[3] for r in log if r[0]=='next']
            if label=='crop-mixed':
                assert len([r for r in log if r[0]=='warm'])==20
                assert len([r for r in log if r[0]=='crop'])==20
                assert back==[1]*21 and forward==[2]*21
                if revised:
                    assert data['stats']['returnPaints'][-1]==0
                    assert data['stats']['returnPackets'][-1]==0
            else:
                assert forward==list(range(2,22)) and back==list(range(20,0,-1))
    if revised:
        assert all(groups['tabs'][key][0]==n for key,n in [('switch',18),('repeat',12),('reapedIn500',13)])
        assert groups['tabs']['reapedIn500'][1]==1
        assert groups['mock']['idle'][0]==20 and groups['mock']['completion'][0]==1
        assert all(r['notice']!=r['completion'] for r in records['mock']['records'])
        for kind in ('paper','long','scan','ten'):
            assert all(groups[kind][key][0]==20 for key in ('launch','cold','hot'))
        for zoom in (1,4):
            for angle in (0,90,180,270):
                assert groups['worker-angles'][f'{zoom}-crop-{angle}'][0]==20
            assert groups['worker-mixed'][f'{zoom}-crop-0'][0]==20
        for name,rec in records.items():
            if name.startswith('chrome-'):
                assert rec['peak']<=2 and len(rec['jumps'])==120
                assert rec['duration'] in (12000,600000)
                assert all(ok and want==actual for _,_,want,actual,ok,*_ in rec['frames'])
                assert rec['frames'][-1][0]-rec['frames'][0][0]>=rec['duration']-100
        if chrome_long:
            for pages in (200,1000,10000):
                for i in range(3):
                    assert records[f'chrome-{pages}-{i}']['duration']==600000
        for sample in ['mixed','long','scan']:
            for i in range(3):
                if worker_long:
                    assert result['worker'][f'worker-{sample}-{i}']['points']>=5990
                r=result['endurance'][f'endurance-{sample}-{i}']
                assert not r['incomplete'] and r['points']>=5990 and not r['missing']
                if r['skipped']:
                    print(sample,i,'unobserved pages',r['skipped'])
    return result


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    folder=Path(sys.argv[1])
    original=json.loads((folder/'before.json').read_text())
    assert original==json.loads((folder/'after.json').read_text())
    assert len(original)>=37
    for name in ('base','first','revised'):
        source=folder/name
        data=read(source if source.exists() else folder/(name+'.jsonl.gz'))
        summary=verify(data,name=='revised',chrome_long=not source.exists() or '--chrome-long' in sys.argv,
                       worker_long=not source.exists() or '--worker-long' in sys.argv)
        print(name,len(data),'records verified, desktop FPS requires independent exposures')
    if not source.exists():
        from stall import inspect
        for name in ('base','first','revised'):
            trace=read(folder/('trace-'+name+'.jsonl.gz'))
            values=inspect(trace['probe'])
            print('trace-'+name,'verified',values['probes'],'checks',values['cancelled'],'cancellations')
        for filename,count in [('rejected',2),('revised-rejected',1)]:
            failures=read(folder/(filename+'.jsonl.gz'))
            if filename=='revised-rejected':
                assert failures['identity']==data['identity']
            detail=report(failures)
            assert len(detail['failed'])==count and all(failures[n]['rc'] for n in detail['failed'])
            print(filename,'retained FAIL',detail['failed'])
