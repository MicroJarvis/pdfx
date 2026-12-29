"""Build a private non-key WK diagnostic from a source copy. Never patch a production checkout."""
from pathlib import Path
import hashlib
import shutil
import subprocess

ROOT = Path.cwd()
LIB = Path("Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib")


def sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def fixtures(folder):
    folder.mkdir()
    shutil.copyfile('tests/paper.pdf', folder/'paper.pdf')
    for kind, n, edge in [('mixed', 200, 512), ('long', 1000, 1024),
                          ('scan', 200, 8192), ('ten', 10000, 0), ('angles', 4, 0)]:
        angles = kind == 'angles'
        objects = ['<< /Type /Catalog /Pages 2 0 R >>',
                   f'<< /Type /Pages /Count {n} /Kids [' +
                   ' '.join(f'{5+i*2} 0 R' for i in range(n)) + '] >>',
                   '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>']
        if edge:
            image = bytes((j*37+j//edge*13) % 256 for j in range(edge*2)) * (edge//2)
            objects.append((f'<< /Type /XObject /Subtype /Image /Width {edge} /Height {edge} '
                            f'/ColorSpace /DeviceGray /BitsPerComponent 8 /Length {len(image)} >>\nstream\n'
                            ).encode()+image+b'\nendstream')
        else:
            objects.append('null')
        for i in range(n):
            resources = '/XObject << /Im 4 0 R >>' if edge else ''
            objects.append(f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {i*90 if angles else 0} '
                           f'/Resources << /Font << /F 3 0 R >> {resources} >> /Contents {6+i*2} 0 R >>')
            ink = ''
            if edge:
                matrix = '612 0 0 792 0 0' if kind == 'scan' else '512 0 0 112 50 44'
                ink += f'q {matrix} cm /Im Do Q\n'
            if kind in ('mixed', 'long', 'angles'):
                ink += f'BT /F 14 Tf 54 744 Td (Synthetic paper: estimation and uncertainty / {i+1}) Tj ET\n'
                for x in [48, 326]:
                    for j in range(34):
                        ink += f'BT /F 10 Tf {x} {710-j*16} Td (Trial {j}: adjusted risk estimates with intervals.) Tj ET\n'
            # An asymmetric gold target inside the central 360 x 240 pt crop.
            ink += '1 0 0 rg 244 428 24 24 re f 0 0 1 rg 382 321 24 24 re f\n'
            ink += ('0 1 0' if i % 2 else '1 0 1')+' rg 296 0 20 792 re f\n'
            objects.append(f'<< /Length {len(ink)} >>\nstream\n{ink}endstream')
        with (folder/(kind+'.pdf')).open('xb') as f:
            f.write(b'%PDF-1.7\n')
            offsets = ['0000000000 65535 f']
            for j, data in enumerate(objects):
                offsets.append(f'{f.tell():010d} 00000 n')
                f.write(f'{j+1} 0 obj\n'.encode())
                f.write(data if isinstance(data, bytes) else data.encode())
                f.write(b'\nendobj\n')
            start = f.tell()
            f.write((f'xref\n0 {len(offsets)}\n'+'\r\n'.join(offsets)+
                     f'\r\ntrailer\n<< /Root 1 0 R /Size {len(offsets)} >>\nstartxref\n{start}\n%%EOF\n').encode())
    for p in folder.glob('*.pdf'):
        p.chmod(0o400)


def patch(path, before, after):
    text = path.read_text()
    assert before in text, before
    path.write_text(text.replace(before, after))


def diagnostic(out, script="wk.js", *, audit=False):
    src = out/'src'
    src.mkdir()
    for name in ("src-tauri", "contracts", "crates"):
        shutil.copytree(name, src/name, ignore=shutil.ignore_patterns("gen","target"))
    for name in ("Cargo.toml","Cargo.lock","tests/reader-trace.js","tests/zotero-smoke.js"):
        (src/name).parent.mkdir(exist_ok=True,parents=True)
        shutil.copyfile(name,src/name)
    shutil.copytree('dist', src/'dist')
    main = src/'src-tauri/src/main.rs'
    patch(src/'src-tauri/build.rs', '== Ok("debug")', '== Ok("release")')
    patch(main, 'all(reader_trace, debug_assertions)', 'reader_trace')
    patch(main, 'all(debug_assertions, feature = "reader-smoke")', 'feature = "reader-smoke"')
    patch(main, 'let grant = zotero_fixture().is_none().then(smoke_path);', '''
    let grant = doc_id.is_none().then(|| {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let list = std::env::var("PERF_LIST").unwrap();
        let name = list.split(',').nth(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).unwrap();
        assert!(matches!(name, "paper"|"mixed"|"long"|"scan"|"ten"|"angles"));
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples").join(format!("{name}.pdf"))
    });''')
    patch(main, 'let grant = doc_id.is_none()', 'println!("PERF open {}", perf_time()); let grant = doc_id.is_none()')
    patch(main, 'fn main() {', '''fn perf_time() -> f64 {
        unsafe extern "C" { fn reader_clock() -> f64; }
        unsafe { reader_clock() }
    }
    fn main() {''')
    patch(main, 'println!("WebView smoke: {report}");', 'println!("PERF {} {report}", perf_time());')
    patch(main, 'let smoke = include_str!("../../tests/reader-smoke.js");', '''
        webview.eval(format!("window.plan={};",json!(std::env::var("PERF_PLAN").unwrap()))).unwrap();
        let smoke = include_str!("../../tests/reader-smoke.js");''')
    patch(main, 'window.incognito = true;', 'window.incognito = true; window.width=1280.; window.height=800.;')
    patch(main, 'from_secs(120)', 'from_secs(900)')
    patch(src/'crates/pdf-worker/src/supervisor.rs', 'let hash = sha256(&bytes);', '''let hash = sha256(&bytes);
        unsafe extern "C" { fn clock_gettime_nsec_np(id: u32) -> u64; }
        println!("PERF hash {}", unsafe {clock_gettime_nsec_np(8)} as f64 / 1e6);''')
    shutil.copyfile(ROOT/'tests/perf'/script, src/'tests/reader-smoke.js')
    if audit:
        from instrument import install
        install(src)
    compile_shell(out)


def compile_shell(out):
    src = out/'src'
    subprocess.run(['cargo','build','--offline','--release','--locked','-p','pdfx','--features','reader-trace',
                    '--target-dir',src/'target'], cwd=src, check=True)
    (out/'wk').mkdir(exist_ok=True)
    release = src/'target/release'
    dep = (release/'pdfx.d').read_text()
    for path in ('crates/library/src/lib.rs', 'crates/pdf-worker/src/supervisor.rs', 'src-tauri/src/main.rs'):
        assert str(src/path) in dep, path
    shutil.copy2(release/'pdfx', out/'wk/pdfx')
    shutil.copy2(out/'pdfx-pdf-worker', out/'wk/pdfx-pdf-worker')
