"""Counterbalanced follow-up using the exact same binaries and sample files."""
from pathlib import Path
import argparse
import json
import os
import tempfile
import time
from run import compiler_count, fingerprints, identities, screen, wk
from summary import summarize


def repeat(folder, final="final", turns=False):
    dest=Path(tempfile.mkdtemp(prefix="repeat-",dir=folder))
    print(dest,flush=True)
    before=json.loads((folder/"before.json").read_text())
    records={}
    if turns:
        runs=[(name,[("turn",kind)]) for kind,order in
              [("long",["base",final]),("scan",[final,"base"]),("ten",["base",final])]
              for name in order]
    else:
        runs=[(name,[("turn","long"),("burst","mixed"),("crop","mixed")])
              for name in ["base",final,final,"base"]]
    for i,(name,plans) in enumerate(runs):
        out=folder/name
        assert before==fingerprints(folder)
        assert identities(out)==json.loads((out/"identity.json").read_text())
        for plan,file in plans:
            for _ in range(90 if not turns or i==0 else 0):
                if not compiler_count():
                    break
                time.sleep(2)
            key=f"turn-{file}-{i}" if turns else f"{plan}-{i}"
            start=compiler_count()
            state=screen()
            keyfile=out/(dest.name+"-"+key+".json")
            rc=wk(out,keyfile.stem,plan,file)
            data=json.loads(keyfile.read_text())
            data.update(compiler=[start,compiler_count()],screen=state,
                        version="base" if name=="base" else "final")
            keyfile.rename(dest/(key+".json"))
            records[key]=data
            with (dest/"repeats.jsonl").open("a") as f:
                print(json.dumps([key,data],separators=(",",":")),file=f)
            assert rc==0 and before==fingerprints(folder)
        assert identities(out)==json.loads((out/"identity.json").read_text())
    assert all(not summarize({key:value})["failed"] for key,value in records.items())


if __name__=="__main__":
    if not __debug__:
        raise SystemExit("Assertions required")
    os.umask(0o077)
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder",type=Path)
    parser.add_argument("--turns",action="store_true",help="recheck long, scan and ten in adjacent pairs")
    args=parser.parse_args()
    repeat(args.folder.resolve(),turns=args.turns)
