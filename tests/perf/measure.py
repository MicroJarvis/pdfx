"""Read only per-process macOS counters. The runner never requests screen access."""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import threading
import time
from prepare import LIB, ROOT, sha, shutil

lib = c.CDLL(None)
lib.clock_gettime_nsec_np.restype = c.c_uint64


def now():
    return lib.clock_gettime_nsec_np(8)/1e6  # CLOCK_UPTIME_RAW, same as reader-window.m


def fingerprints(d):
    return {str(p.relative_to(ROOT) if ROOT/'tests' in p.parents else p.name):
            [sha(p), p.stat().st_size, p.stat().st_mtime_ns]
            for p in sorted([*(ROOT/'tests').rglob('*.pdf'), *d.glob('samples/*.pdf')])}


def setup(d):
    home = d/'home'
    (home/LIB).parent.mkdir(parents=True)
    shutil.copyfile(Path.home()/LIB, home/LIB)
    assert sha(home/LIB) == 'fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8'
    subprocess.run(['clang','tests/perf/launch.c','-o', d/'launch'],check=True)


def env(d):
    return dict(HOME=str(d/'home'), CFFIXED_USER_HOME=str(d/'home'),
                PATH='/usr/bin:/bin:/usr/sbin:/sbin', TMPDIR=str(d/'home'),
                PDFX_TRACE_BACKGROUND='1')


def sample(pid, exe, *, cpu=False):
    ids = (c.c_int*8192)()
    n = lib.proc_listallpids(ids,c.sizeof(ids))
    assert 0 < n < len(ids)
    result = {}
    for p in [pid]+ids[:n]:
        if p in result or not p:
            continue
        name = c.create_string_buffer(128)
        lib.proc_name(p,name,len(name))
        if p != pid and not (name.value.startswith(b'com.apple.WebKi') or name.value.startswith(b'pdfx')):
            continue
        if p != pid and lib.responsibility_get_pid_responsible_for_pid(p) != pid:
            continue
        path = c.create_string_buffer(4096)
        if not lib.proc_pidpath(p,path,len(path)):
            continue
        actual = Path(os.fsdecode(path.value))
        if p == pid and actual == exe:
            role = exe.name
        elif actual == exe.with_name('pdfx-pdf-worker'):
            role = 'worker'
        elif actual.name.startswith('com.apple.WebKit.') and 'WebKit.framework' in actual.parts:
            role = actual.name.split('.')[3]
        else:
            continue
        info = (c.c_uint64*12)() # rusage_info_v0, UUID then 10 uint64 fields
        if not lib.proc_pid_rusage(p,0,c.byref(info)):
            buffer = c.create_string_buffer(8*4096)
            fds = lib.proc_pidinfo(p,1,0,buffer,len(buffer))
            if role=="worker":
                bsd = (c.c_uint32*64)()
                if lib.proc_pidinfo(p,3,0,c.byref(bsd),c.sizeof(bsd))<=0:
                    continue  # exited mid-sample
                assert bsd[4]==pid
            result[p] = [role, info[8], info[9], fds//8, info[10]]
            if cpu:
                # Existing rusage snapshot, user + system CPU in Mach ticks.
                result[p].append(info[2]+info[3])
    return result


def wk(out, name, plan, files, *, visible=False):
    d = out.parent
    exe = out/'wk/pdfx'
    environment = dict(env(d),PERF_PLAN=plan,PERF_LIST=files)
    if visible:
        environment.pop('PDFX_TRACE_BACKGROUND')
    # Preserve the last IPC and frame records even if the process watchdog
    # fires before JSON assembly. No stderr, paths or arbitrary stdout.
    timebase = (c.c_uint32*2)()
    assert lib.mach_timebase_info(c.byref(timebase))==0 and timebase[1]
    trace = (out/(name+'.trace')).open('x', buffering=1) if plan in ('endurance','desktop','fault') else None
    start = now()
    p = subprocess.Popen([d/'launch', exe],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,
                         env=environment,text=True)
    rows = []
    errors=[]
    def collect():
        tick = start
        while p.poll() is None:
            t = now()
            try:
                values = sample(p.pid,exe,cpu=trace is not None)
            except Exception as error:
                errors.append(str(error))
                break
            rows.append([t,now(),values])
            tick += 100
            time.sleep(max(0,(tick-now())/1000))
    thread = threading.Thread(target=collect)
    thread.start()
    lines=[]
    actions=[]
    def capture():
        for line in p.stdout:
            if trace and line.startswith(('PERF ', 'PIPE ', 'QUEUE ', 'ACQUIRED ')):
                trace.write(line)
            lines.append(line)
            if plan in ('turn','crop') and line.startswith('PERF ') and ' ["' in line and '["done"]' not in line:
                t=now()
                try:
                    values=sample(p.pid,exe)
                    actions.append([float(line.split()[1]),t,now(),values])
                except Exception as error:
                    errors.append(str(error))
    reader=threading.Thread(target=capture)
    reader.start()
    try:
        p.wait(timeout=720 if plan in ('endurance','desktop') else 180)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait()
    reader.join()
    if trace:
        trace.close()
    log=''.join(lines)
    thread.join()
    print(name, p.pid,p.returncode,log[-180:],errors,flush=True)
    (out/(name+'.json')).write_text(json.dumps(dict(pid=p.pid,start=start,rc=p.returncode,errors=errors,
        cpuTimebase=list(timebase) if trace else None,
        events=[s for s in log.splitlines() if s.startswith(('PERF ','SCROLLER ','PIPE ','QUEUE ','ACQUIRED '))],memory=rows,actions=actions)))
    return p.returncode


def suite(out):
    for kind in ('mixed','paper','long','scan','ten'):
        for i in range(20):
            wk(out, f'{kind}-{i:02}', 'cold', f'{kind},{kind}')
    wk(out, 'crop', 'crop', 'mixed')
    for file in ('mixed','long','scan','ten'):
        wk(out, 'turn-'+file, 'turn', file)
    wk(out, 'burst', 'burst', 'mixed')
    wk(out, 'tabs', 'tabs', 'mixed,long,scan'+',mixed'*12)
