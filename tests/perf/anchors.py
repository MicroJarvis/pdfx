"""Optional S5 supplement after run.py. Never changes global scrollbar preferences."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from prepare import diagnostic, sha
from measure import env, fingerprints


def run(d):
    before=fingerprints(d)
    assert before==json.loads((d/'before.json').read_text())
    out=Path(tempfile.mkdtemp(prefix='anchors-',dir=d))
    product=d/('revised' if (d/'revised').is_dir() else 'final')
    shutil.copy2(product/'pdfx-pdf-worker',out/'pdfx-pdf-worker')
    diagnostic(out,script='anchors.js')
    print("Shell",sha(out/'wk/pdfx'),flush=True)
    codes=[]
    for style in ['WhenScrolling','Always']:
        path=out/(style+'.log')
        with path.open('w') as log:
            p=subprocess.run([d/'launch',out/'wk/pdfx','-AppleShowScrollBars',style],
                env=dict(env(d),PERF_PLAN=style,PERF_LIST='ten'),stdout=log,stderr=subprocess.STDOUT,
                timeout=180)
        codes.append(p.returncode)
        print(style,p.returncode,path,flush=True)
    assert before==fingerprints(d)
    return any(codes)


if __name__=='__main__':
    os.umask(0o077)
    raise SystemExit(run(Path(sys.argv[1]).resolve()))
