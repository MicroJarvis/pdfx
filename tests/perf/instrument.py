"""Private instrumentation for the follow-up. No product IPC or grants added."""
from prepare import ROOT, patch


def script_for_run():
    tests = ROOT/'tests/perf'
    shell = (tests/'wk.js').read_text()
    script = shell.replace('  async function open(', (tests/'endurance.js').read_text()+chr(10)+'  async function open(')
    script = script.replace('if (plan==="steady")', '''if (plan==="endurance" || plan==="desktop" || plan==="fault") await endurance();
    if (plan==="steady")''')
    script = script.replace('JSON.stringify(row)', 'JSON.stringify(auditRow(row))')
    return (tests/'audit.js').read_text()+(tests/'journal.js').read_text()+(tests/'guards.js').read_text()+script


def install(src):
    (src/'tests/reader-smoke.js').write_text(script_for_run())
    main=src/'src-tauri/src/main.rs'
    patch(main, '''if trace::background() {
            let window =''', '''{
            let w = &mut context.config_mut().app.windows[0];
            w.incognito = true; w.width=1280.; w.height=800.;
        }
        if trace::background() {
            let window =''')
    # Tap the generated JS bridge only inside the private copy. The host object
    # is immutable. Delegate the original invocation without changing arguments.
    asset, = (src/'dist/assets').glob('index-*.js')
    token='window.__TAURI_INTERNALS__.invoke('
    assert asset.read_text().count(token)==1
    patch(asset,token,'(window.auditInvoke ?? window.__TAURI_INTERNALS__.invoke)(')
    instrument_queue(src)


def instrument_queue(src):
    worker=src/'crates/pdf-worker/src/supervisor.rs'
    lock = 'let _permit = self.pipe.lock().await;'
    code=worker.read_text()
    if lock not in code:
        lock='let mut slot = self.process.lock().await;'
    index=code.index(lock,code.index('async fn perform('))
    before='''let journal=std::env::var("PERF_PLAN").is_ok_and(|p| matches!(p.as_str(),"endurance"|"desktop"|"fault"))
            && matches!(&action, Action::Render { .. });
        if journal { println!("QUEUE {}",key.request_id); }
        let entered=std::time::Instant::now();
        '''
    after='''let queued=entered.elapsed().as_micros();
        if journal { println!("ACQUIRED {} {}",key.request_id,queued); }'''
    worker.write_text(code[:index]+before+lock+after+code[index+len(lock):])
    for kind, data in [('Rendered','pixels'), ('Cropped','png')]:
        token=f'(Output::{kind}(info, {data}), None)'
        patch(worker,token,'''if journal || std::env::var("PERF_PLAN").is_ok_and(|p| p=="crop" || p=="turn") {
                    println!("PIPE {} {} {} {}", key.request_id, queued, entered.elapsed().as_micros(), '''+data+'''.len());
                }
                '''+token)
