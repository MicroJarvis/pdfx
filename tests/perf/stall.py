"""After protocol.py --compare, replay the first minute of the long-document sweep."""
import math
from pathlib import Path
import shutil
import subprocess
import sys
from review import events, peak
from summary import stats


def diagnostic_script():
    tests=Path(__file__).resolve().parent
    shell=(tests/'wk.js').read_text()
    action=(tests/'endurance.js').read_text()
    # Identical first minute, including the initial logging round trip, geometry,
    # initial page, speed, callback cadence and 15 s failure threshold.
    action=action.replace('if (t-lastGood>15000) throw Error("persistent blank");','''if (t-lastGood>15000) {
      await log(["pending", batch, [t-start,y,expected,actual,+ok,clock()-t]]);
      throw Error("persistent blank");
    }''')
    action=action.replace('elapsed===600000','elapsed>=60000')
    action=action[:action.index('  await wait("return to origin"')]+'''  const goal=Math.ceil((m.scrollTop+height/2-10)/(1056*z+20));
  await wait("final page",()=>ready(goal));
  await log(["final",goal,clock()-start]);
}'''
    assert 'if (t-lastGood>15000) {' in action and 'if (elapsed>=60000) break' in action
    shell=shell.replace('  async function open(',action+'\n  async function open(')
    shell=shell.replace('if (plan==="steady")','if (plan==="trace") await endurance();\n    if (plan==="steady")')
    return (tests/'audit.js').read_text()+(tests/'stall.js').read_text()+shell.replace(
        'JSON.stringify(row)','JSON.stringify(auditRow(row))')


def build(product,src,out):
    from protocol import identities, save, verify
    verify(product)
    out.mkdir()
    (out/'wk').mkdir()
    for name in ['pdfx','pdfx-pdf-worker','wk/pdfx-pdf-worker']:
        shutil.copy2(product/name,out/name)
    shell=src/'tests/reader-smoke.js'
    supervisor=src/'crates/pdf-worker/src/supervisor.rs'
    saved={p:p.read_bytes() for p in [shell,supervisor]}
    try:
        shell.write_text(diagnostic_script())
        token='p=="crop" || p=="turn"'
        code=supervisor.read_text()
        assert code.count(token)==2
        supervisor.write_text(code.replace(token,'p=="trace"'))
        subprocess.run(['cargo','build','--offline','--release','--locked','-p','pdfx','--features',
                        'reader-trace','--target-dir',src/'target'],cwd=src,check=True)
        shutil.copy2(src/'target/release/pdfx',out/'wk/pdfx')
    finally:
        for path,content in saved.items():
            path.write_bytes(content)
    save(out/'identity.json',identities(out))


def inspect(x):
    log=list(events(x))
    assert not x['rc'] and not x['errors'] and log[-1][1]==['done']
    assert log[0][1][4:10]==[1280,800,2,881,678,841/816]
    start,t0=next((s,r[1]) for s,r in log if r[0]=='scroll-start')
    rows=[a for _,r in log if r[0]=='frames' for a in r[2]]
    assert rows[-1][0]>=60000 and log[-2][1][:2]==['final',rows[-1][2]]
    for t,y,n,actual,ok,cost in rows:
        assert y==math.floor(t*678/1000+.5) and n==math.ceil((y+339-10)/(1056*841/816+20))
        assert not ok or n==actual
    trace=[event for _,r in log[:-1] for event in r[-1]]
    workers={k for t,_,v in x['memory'] if t>=start for k,a in v.items() if a[0]=='worker'}
    pages={}
    for n in range(23,28):
        selected=[r for r in rows if r[2]==n]
        assert selected and any(r[4] for r in selected)
        first=selected[0]
        ready=next(r[0] for r in selected if r[4])
        pages[n]=dict(first=first[0],nav=first[3],ready=ready,elapsed=ready-first[0],
                      failed=sum(1-r[4] for r in selected),maxProbe=max(r[5] for r in selected))
    a,b=pages[23]['first'],max(r[0] for r in rows if r[2]==27)
    subset=[r for r in trace if a<=r[0]-t0<=b]
    calls={r[2]:r for r in trace if r[1]=='request'}
    pending={r[2] for r in trace if r[1]=='cancel'}
    responses=[r for r in trace if r[1] in ('reply','reject') and r[3]=='render_page']
    assert all(r[2] in calls for r in responses)
    assert pending.issubset(calls)
    return dict(pages=pages,workers=sorted(workers),peak=peak(x['memory'])['footprint'],
                load=[sum(n>0 for _,n,_ in x['load']),len(x['load'])],
                probes=len(rows),failed=sum(1-r[4] for r in rows),cancelled=len(pending),
                scrolls=sum(r[1]=='scroll' for r in subset),
                paints=sum(r[1]=='paint' for r in subset),
                render=len(calls),replies=len(responses),window=[a,b],
                localCancel=sum(r[1]=='cancel' for r in subset),
                localRender=sum(r[1]=='request' for r in subset),
                localReject=sum(r[1]=='reject' for r in subset),
                checks=stats([v[0]-u[0] for u,v in zip(rows,rows[1:]) if a<=v[0]<=b]))


def replay(d,sources):
    from protocol import collect, verify
    outputs=[]
    for name,(product,src) in sources.items():
        out=d/('trace-'+name)
        build(product,src,out)
        outputs.append(out)
    failed=[]
    for out in outputs:
        try:
            x=collect(out,'probe','trace','long')
            print(out.name,inspect(x),flush=True)
        except AssertionError:
            verify(out)
            failed.append(out.name)
    if failed:
        raise SystemExit('Failed trace retained: '+str(failed))


if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Assertions required')
    root=Path(sys.argv[1]).resolve()
    replay(root,{name:(root/name,root/name/'src') for name in ('base','first','revised')})
