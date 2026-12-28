"""Require complete evidence and verify final reader invariants offline."""
from pathlib import Path
import json
import sys
from summary import summarize


def check(records, baseline=False):
    summary=summarize(records)
    if summary["failed"]:
        raise ValueError(summary["failed"])
    groups=summary["groups"]
    assert len(records["after"])>=37
    for name in ["mixed","paper","long","scan","ten"]:
        group=groups[name]
        assert group["digest"][0]==40 and all(group[k][0]==20 for k in ("launch","cold","hot"))
        if name!="paper":
            assert groups["turn-"+name]["turn"][0]==40
    assert groups["burst"]["turn"][0]==40
    assert all(groups["crop"][k][0]==20 for k in ("mark-back","warm","crop"))
    assert groups["tabs"]["switch"][0]==18 and groups["tabs"]["repeat"][0]==12
    assert groups["tabs"]["reapedIn500"][0]==13
    assert len(records["native"])==6
    for z in (1,4):
        for angle in (0,90,180,270):
            assert groups["worker-angles"][f"{z}-crop-{angle}"][0]==20
        assert groups["worker-mixed"][f"{z}-crop-0"][0]==20
    assert groups["mock"]["completion"][0]==1 and groups["mock"]["idle"][0]==20
    for count in (1000,10000):
        sample=records[f"chrome-{count}"]
        assert sample["peak"]<=2 and len(sample["jumps"])==120
        if not baseline:
            assert all(ok and expected==actual for _,_,expected,actual,ok,*_ in sample["frames"])
    if not baseline:
        assert all(row["notice"]!=row["completion"] for row in records["mock"]["records"])
        assert groups["tabs"]["reapedIn500"][1]==1
        assert groups["steady"]["growth"][0]==1
        assert all(k+"-footprint" in groups["steady"] for k in ("pdfx","Networking","WebContent","GPU","worker"))
    return summary


if __name__=="__main__":
    if not __debug__:
        raise SystemExit("Assertions required")
    folder=Path(sys.argv[1])
    before=json.loads((folder/"before.json").read_text())
    for name in ("base","final"):
        items=dict(json.loads(s) for s in (folder/(name+".jsonl")).read_text().splitlines())
        assert items["after"]==before
        check(items,name=="base")
        print(name,len(items),"records verified")
