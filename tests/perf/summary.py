"""Recompute from archived JSON lines or a run.py output directory."""
from collections import defaultdict
import json
import math
from pathlib import Path
from statistics import median
import sys

MIB = 1 << 20


def stats(values):
    xs = sorted(values)
    return [len(xs), *(round(xs[math.ceil(p*len(xs))-1], 3) for p in (.05,.50,.95,.99,1))]


def archive(folder):
    records = {p.stem: json.loads(p.read_text()) for p in sorted(folder.glob("*.json"))}
    with (folder/"raw.jsonl").open("w") as f:
        for key, value in records.items():
            print(json.dumps([key,value],ensure_ascii=False,separators=(",",":")),file=f)
    return records


def intervals(x, rows, series):
    add = lambda name, value: series[name].append(value)
    t_open = x['start']
    primed=set()
    marked=any('["crop",' in e for e in x["events"])
    last = scroll = None
    for event in x["events"]:
        if not event.startswith("PERF "):
            continue
        _, stamp, data = event.split(" ",2)
        if stamp=="open":
            t_open=float(data)
        elif stamp=="hash":
            add("digest",float(data)-t_open)
        else:
            t=float(stamp)
            r=json.loads(data)
            kind=r[0]
            if kind=="scroll-start":
                scroll=t
            if kind=="scroll-end" and scroll:
                values=[(s,sum(p[2] for p in v.values())/MIB) for s,_,v in rows if scroll<=s<t and v]
                start=median(n for s,n in values if s<scroll+60000)
                end=median(n for s,n in values if s>=t-60000)
                add("first60",start)
                add("last60",end)
                add("growth",end-start)
            if kind=="scroll":
                add("settled",r[2]-r[1])
            if kind=="cold":
                add("launch",t-x['start'])
            if kind in ("cold","hot","switch","repeat"):
                add(kind,t-t_open)
            if kind in ("warm","next","back","crop"):
                # The first marked round trip primes the return path.
                if kind in ("next","back") and marked:
                    key = "mark-"+kind
                    if kind not in primed:
                        primed.add(kind)
                        add("prime-"+kind,r[2]-r[1])
                    else:
                        add(key,r[2]-r[1])
                else:
                    add(kind,r[2]-r[1])
                if kind in ("next","back"):
                    add("turn",r[2]-r[1])
            if kind in ("one","all"):
                after=[(s,v) for s,_,v in rows if s>=t and v]
                if kind=="all":
                    idle=next((s for s,v in after if s<t+500 and all(p[0]!="worker" for p in v.values())),None)
                    add("reapedIn500",int(idle is not None))
                    if idle is not None:
                        add("workerAbsentAfter",idle-t)
                    last=t
                if after:
                    v=min(after,key=lambda pair: abs(pair[0]-t-400))[1]
                    add(kind+"400",sum(p[2] for p in v.values())/MIB)
    if last:
        v=next((v for t,_,v in reversed(rows) if t>=last and v),None)
        if v:
            add("end",sum(p[2] for p in v.values())/MIB)


def summarize(records):
    groups=defaultdict(lambda:defaultdict(list))
    failed=[]
    for name,x in records.items():
        if name=="native":
            for sample in x:
                g=groups["worker-"+sample["name"]]
                if sample["rc"]:
                    failed.append(sample["name"])
                for key,start,end,_ in sample["calls"]:
                    g[key].append(end-start)
                for _,row in sample["memory"]:
                    for values in row.values():
                        g["rss"].append(values[1]/MIB)
                        g["footprint"].append(values[2]/MIB)
        elif name=="mock":
            if x.get("failure") or len(x["records"])!=21:
                failed.append(name)
            g=groups[name]
            for rec in x["records"]:
                if rec.get("blocked")!=5 or "idle" not in rec:
                    failed.append(name)
                    continue
                if rec["completion"]:
                    g["completion"].append(rec["idle"]-rec["start"])
                    if rec["notice"]:
                        failed.append(name)
                else:
                    g["idle"].append(rec["idle"]-rec["start"])
                    g["notice"].append(int(rec["notice"]))
        elif name.startswith("chrome-"):
            g=groups[name]
            if x.get("failure"):
                failed.append(name)
            frames=x["frames"]
            buckets=[0]*(x.get("duration",12000)//1000)
            prev_t=prev_y=None
            missed=stale=0
            for t,y,expected,actual,ok,dom,canvases,size,probe in frames:
                g["sections"].append(dom)
                g["canvases"].append(canvases)
                g["rgbaMiB"].append(size/MIB)
                g["probe"].append(probe)
                stale+=expected!=actual
                if not ok:
                    missed+=1
                    continue
                if prev_y!=y:
                    if prev_t is not None:
                        g["interval"].append(t-prev_t)
                        second=int((t-frames[0][0])/1000)
                        if second<len(buckets):
                            buckets[second]+=1
                    prev_t,prev_y=t,y
            g["fps"]=buckets
            g["unready"]=[missed]
            g["staleNav"]=[stale]
            g["lostSlots"]=[60*len(buckets)-sum(buckets)]
            for z,n,start,end,wait,expected,actual,ok,*_ in x["jumps"]:
                if not (ok and expected==actual==n+1):
                    failed.append(name)
                g["jump"].append(end-start)
                g[f"zoom{z:.2f}"].append(end-start)
        elif "events" in x:
            g=groups[name.rsplit("-",1)[0] if name[-1].isdigit() else name]
            rows=x["memory"]
            if x["rc"] or x.get("errors") or not rows or not x["events"] or '["done"]' not in x["events"][-1]:
                failed.append(name)
            intervals(x,rows,g)
            if name.startswith("crop") and any('["crop",' in event for event in x["events"]):
                last=max(float(event.split()[1]) for event in x["events"] if '["crop",' in event)
                for s,_,v in rows:
                    if s<=last and v:
                        g["throughCrop"].append(sum(p[2] for p in v.values())/MIB)
            for (s,_,_), (t,_,_) in zip(rows,rows[1:]):
                g["sampling"].append(t-s)
            for t,end,row in rows:
                if not row:
                    continue
                g["span"].append(end-t)
                for i,label in [(1,"rss"),(2,"footprint")]:
                    g[label].append(sum(v[i] for v in row.values())/MIB)
                    for v in row.values():
                        g[v[0]+"-"+label].append(v[i]/MIB)
    return dict(failed=failed,columns=["N","P05","P50","P95","P99","max"],
                groups={name:{k:stats(v) for k,v in group.items()} for name,group in groups.items()})


if __name__=="__main__":
    path=Path(sys.argv[1])
    data=archive(path) if path.is_dir() else dict(json.loads(line) for line in path.read_text().splitlines())
    result=summarize(data)
    print(json.dumps(result,indent=2))
    sys.exit(bool(result["failed"]))
