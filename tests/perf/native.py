"""Unmodified release worker over its binary protocol. No display timings."""
import json
from pathlib import Path
import struct
import subprocess
import threading
import time
import zlib
from measure import sample, now, env


def pixel_check(png, rotation):
    assert png[:8] == b'\x89PNG\r\n\x1a\n'
    data = bytearray()
    i = 8
    while i < len(png):
        n, key = struct.unpack_from('>I4s',png,i)
        body = png[i+8:i+8+n]
        assert zlib.crc32(key+body)==struct.unpack_from('>I',png,i+8+n)[0]
        if key==b'IHDR':
            assert struct.unpack('>IIBBBBB',body)==(1440,960,8,6,0,0,0)
        if key==b'IDAT':
            data.extend(body)
        i += n+12
    assert key == b'IEND' and i==len(png)
    return zlib.decompress(data)


class Pipe:
    def __init__(self, worker):
        self.proc = worker
        self.epoch = self.seq = 0

    def call(self, body, data=b''):
        self.seq += 1
        key = dict(v=1, epoch=self.epoch, seq=0, requestId=f'r{self.seq}', streamId=f's{self.seq}')
        h = json.dumps(dict(envelope=key,body=body)).encode()
        p = self.proc
        t = now()
        p.stdin.write(struct.pack('>I',len(h))+h)
        p.stdin.write(data)
        p.stdin.flush()
        size = struct.unpack('>I',p.stdout.read(4))[0]
        assert size<=4<<20
        result = json.loads(p.stdout.read(size))
        assert result['envelope']==dict(key,seq=1),result
        response = result['body']['Ok']
        n = 0
        if 'Rendered' in response:
            b = response['Rendered']
            n = b['width']*b['height']*4
        elif 'Cropped' in response:
            n = response['Cropped']['byteLength']
        pixels = p.stdout.read(n)
        end = now()
        assert len(pixels)==n
        return response,pixels,[t,end]


def bench(out):
    raw = []
    shots = out/'shots'
    shots.mkdir()
    for name in ['paper','mixed','long','scan','ten','angles']:
        source = (out.parent/'samples'/(name+'.pdf')).read_bytes()
        exe = out/'pdfx-pdf-worker'
        start = now()
        p = subprocess.Popen([exe],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env(out.parent))
        memory = []
        def collect():
            tick = start
            while p.poll() is None:
                memory.append([now(),sample(p.pid,exe)])
                tick+=100
                time.sleep(max(0,(tick-now())/1000))
        thread = threading.Thread(target=collect)
        thread.start()
        pipe = Pipe(p)
        rec = dict(name=name,start=start,pid=p.pid,memory=memory,calls=[])
        raw.append(rec)
        def call(label, command, payload=b''):
            reply, pixels, timing = pipe.call(command,payload)
            rec['calls'].append([label,*timing,len(pixels)])
            return reply, pixels
        try:
            assert call('health','Health')[0]=='Ready'
            pipe.epoch=1
            pages = call('open',{'Open':dict(size=len(source))},source)[0]['Opened']['pages']
            rec['pages']=len(pages)
            for z in [1,4]:
                for i in range(20 if len(pages)>20 else len(pages)):
                    for label in ('fresh','repeat'):
                        args = dict(pageIndex=i,viewRev=z,zoom=z,dpr=2,tileOrigin=[0,0])
                        reply, rgba = call(f'{z}-{label}',dict(Render=args))
                        tile = reply['Rendered']
                        assert tile['pageIndex']==i and tile['viewRev']==z and len(rgba)==4*1024*1024
                        if label=='fresh':
                            first=rgba
                        else:
                            assert rgba==first
                if name in ('angles','mixed'):
                    for i in range(4 if name=='angles' else 1):
                        page = pages[i]
                        w,h = page['width'],page['height']
                        bbox = [.5-180/w,.5-120/h,.5+180/w,.5+120/h]
                        for k in range(20):
                            angle=page['pdfRotate']
                            reply, png = call(f'{z}-crop-{angle}',dict(Crop=dict(pageIndex=i,bbox=bbox,dpi=288)))
                            crop=reply['Cropped']
                            assert (crop['width'],crop['height'],crop['pageIndex'])==(1440,960,i)
                            if k==0:
                                pixel_check(png,angle)
                                (shots/f'{name}-{z}-{angle}.png').write_bytes(png)
                                reference=png
                            assert reference==png
        finally:
            p.stdin.close()
            try:
                p.wait(timeout=4)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
            rec.update(rc=p.returncode,stop=now())
            thread.join()
            (out/'native.json').write_text(json.dumps(raw))
            assert p.returncode==0
    subprocess.run(['node','tests/perf/png.mjs',shots],check=True)
