# M3-S5　万页滚动、隐藏恢复和适宽（#25）

2026-12-28，macOS 27.3 arm64，基线 `b85dc700730fe0834de79dcd6be19d9690e05448`。仅用仓内生成的 `target/reader-long.pdf`，10,000 页，612 × 792 pt，SHA-256 `0cd6bbda70a30226fdbb32e521b465c1ac91b8dda070701e29e22d0bdedd38c8`。测试壳为 debug Tauri + 真 WKWebView，实际加载相同 release worker 和 PDFium，DPR 2。使用独立缓存，未改系统偏好。源 PDF 只读。

## 三项定性

1. **329% 错页**。事项 276 e4274 / e4769 的 d0e82d7 第 3 击从 9999 错到 9998，物理差 −212，目标页顶 483。原两版对照各 72/72 通过。此次普通隐藏未见该错页。额外在恢复时只向自有 NSWindow 的命中视图直接投递一次局部像素滚轮，NS +212 → WK wheel −212 → 首个 scroll 从 15996445 到 15996233，中心页 9998，目标页顶 483，红色，18 秒超时。说明新的滚动输入足以产生这个特征。没有证据指认历史输入来源。另证实零尺寸下归零可覆盖锚点，后果可达第一页，详见下文。
2. **800% 页顶偏移**。63ed2750 第 12 击物理位置 +9，仍在末页，页顶 −27。此次正常隐藏未见该偏移。单独在第 12 击恢复时通过 JS 写入 +9，首次异位在 setter 返回，15997879 → 15997888，瞬时页顶 10，虚拟页重排后 −29，末页红色，原时限和页顶检查失败。正控证明同页也会失败。另证实压缩倍率下的连续缩放累积舍入漂移，但没有证据证明历史单击内发生过相同的缩放序列。
3. **17 px 适宽**。事项 275 e5151 / e5201 的 78f925f9 以 1103 算出 324.15%，旧脚本硬等 329%，168 个槽均未起击。当前基线已改用外层分栏宽，经典滚动条下反而把 1103 当成 1120，造成 17 px 横向溢出。烟测还在等 `clientWidth === innerWidth`。新两进程对照及第三进程反证见下。历史记录缺同时刻的有效偏好与外框，不能倒推当时系统设置。

## 实窗和适宽

每次从新进程启动，顺序为默认、仅进程参数 `-AppleShowScrollBars WhenScrolling`，再加 `Always`。前两者均为 overlay，第三个进程才形成占位对照。SCROLLER 行保存 NSArgumentDomain 键、有效键、NSScroller.preferredScrollerStyle、PID、frame 和 DPR。尺寸来自 WK 的同帧 DOM 和实际 ResizeObserver 回调。三个宿主内框均 1120 × 760，收起侧栏后分栏宽、父框宽、viewport rect 和 offsetWidth 均 1120，四边框 0，双轴 overflow 为 auto。

| 参数 / 有效值 / NS 样式 | 适宽 client 基线 → 修后 | scrollWidth 基线 → 修后 | 修后第 5 次 client |
| --- | --- | --- | --- |
| 空 / 空 / overlay | 1120 × 638 → 同 | 1120 → 1120 | 1120 × 638 |
| WhenScrolling / 同 / overlay | 1120 × 638 → 同 | 1120 → 1120 | 1120 × 638 |
| Always / 同 / legacy | 1103 × 621 → 1103 × 638 | 1120 → 1103 | 1103 × 620 |

当前 classic 下 RO 在侧栏收起时由 704 → 1103，放大横向溢出后 clientHeight 从 638 → 621 → 620，末次外框高 637。扣边框后的宽差 17，overlay 为 0。生产适宽先保留本地对照翻译的未拆分宽度策略，双栏先扣分隔线再平分，最后每栏扣本栏实测 `offsetWidth - clientWidth`。无边框视口的 `scrollbar-gutter` 从 auto 改 stable，避免临界高度滚动条反复出现和消失。overlay 不预扣宽度。

烟测在放大前取有效宽 W，每一步独立校验 `(W - 40) / 816 × 1.2^i`，误差小于 1e−10。逻辑高度用 `(1056 × zoom + 20) × 10000 + 20` 独立验算，误差小于 1 px。下表为实测百分比，四舍五入显示。

| 条件 | 适宽 | 第 1 次 | 第 2 次 | 第 3 次 | 第 4 次 | 第 5 次 | 第 5 次逻辑高 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| overlay 前后、classic 基线 | 132.352941 | 158.823529 | 190.588235 | 228.705882 | 274.447059 | 329.336471 | 34977951.294 |
| classic 修后 | 130.269608 | 156.323529 | 187.588235 | 225.105882 | 270.127059 | 324.152471 | 34430520.894 |

第 5 次重绘和物理轨道校验后，classic 还要单独捏合到固定 `1080/816 × 1.2^5`，两模式均跑原 329% 和 800% 全部点击。末页底边相对滚动内容区校验，保留 20 px 留白和小于 2 px 的误差。原烟测的合成 gesture 和 wheel 事件不冒泡，现有监听在父容器，原 800% 止于倍率等待。修正派发路径。基线的 debug trace 还漏注册 IPC，已在原编译开关下补齐。

## 逐击对照

基线先保留旧脚本结果，再以相同观测壳补足原脚本未执行的操作。基线观测时产品源码无差异，记录适宽预测差异后按历史固定倍率继续。每进程从末页底部开始，每轮上一页、下一页各一次，每档三轮。下表中的页顶是目标页顶到视口顶的实际 CSS px，期望 20。默认和 WhenScrolling 各一进程。各行前三列定义固定槽位，所有数值均为前后相同的读回值。

| 击号 | 倍率、轮次 | 目标 | overlay scrollTop / 页顶 | classic scrollTop / 页顶 |
| --- | --- | ---: | ---: | ---: |
| 1、3、5 | 329%，1、2、3 | 9999 | 15996445 / 19 | 15996455 / 19 |
| 2、4、6 | 329%，1、2、3 | 10000 | 15998045 / 19 | 15998054 / 21 |
| 7、9、11 | 800%，1、2、3 | 9999 | 15996279 / 19 | 15996293 / 22 |
| 8、10、12 | 800%，1、2、3 | 10000 | 15997879 / 19 | 15997893 / 22 |

基线 `pre` 三个 PID 90543、92682、94454，修后 `confirm` 为 47138、47599、48907，分别对应上述启动顺序。每批 36/36 击，两个倍率各 18 击，末页错页 0/18，上一页错页 0/18，同步值到稳定值偏差全部 0。329% 页顶误差 −1 × 15、+1 × 3，800% 为 −1 × 12、+2 × 6。基线 hidden 到达 27–40 ms，持续 656–673 ms，修后分别为 28–45 和 653–686 ms。基线进程最终均退出 1，原因是点击之后的受控测试失败，详见下表。修后三进程退出 0，父子文件身份、序号、校时、原生和 WK 显隐齐全，丢包 0。

每击仍须 18 秒内完成、至少稳定 160 ms、隐藏在 33 ±15 ms 且持续 650 ±50 ms。目标页顶误差限一个物理步长向上取整，即 3 / 6 CSS px。必须读回目标页码、中心 DOM 命中、当前代次 RGBA（9999 蓝、10000 红）。账本用目标页、独立固定倍率、clientHeight 和轨道闭式公式重算最近整数滚动值。同步后有异位，即便末值回正也单列失败。

### 受控场景与修复

| 场景（每批三个进程 × 两档） | 基线 | 修后 |
| --- | --- | --- |
| 单独零高、零宽、display:none 后还原 | 18/18 正确，但零高时仍重算写入 | 18/18 正确，忽略无效几何 |
| 零高或零宽期间显式写 0，再恢复相同尺寸 | 错页 12/12，全部到第 1 页 | 错页 0/12，全部精确回到末页原轨道值 |
| 连续变倍三轮 | 2/6 精确，四次 overlay 末值 +3 物理 px | 6/6 精确 |
| 后续主动滚动 −212 | 6/6 保留 | 6/6 保留 |

* RO 和 scroll 曾把零高时的 scrollTop 当作有效位置，零宽时又能在恢复测量中将原锚点覆盖。现在任一尺寸不可用就暂停采样，保留有效宽和阅读点。恢复时即便尺寸没变也触发一次布局投影，并在提交前拒绝无效读回。visibilitychange 重新测量，正常显隐和新滚动不强制复位。零尺寸与写零为真实 WK 中的受控 CSS / JS 扰动，普通隐藏未观测到零尺寸。
* 329% 三轮路径为 500 → 700 → 550 → 450 → 329%，800% 为 450 → 400 → 550 → 600 → 800%。相同末页起点，overlay 页顶分别从 19 变 13 和 3，修后均为 19。classic 前后均为 21 / 22。独立 WK 探针请求 16,000,000、34,977,951、84,680,020，实际高度为 16,000,000、33,554,428、33,554,428。现有轨道完整且低于 2²⁴，逻辑坐标以 JS 双精度计算。问题在于物理取整，一步约为 2.186 / 5.293 逻辑 px。原逻辑只留不足 1 逻辑 px 的残差，逐轮改变锚点。现在仅当同页、中心可达且读回等于预计取整值时保留原纵向阅读点，越界或新输入使用实测位置。
* 引用返回曾在两帧后补写旧位置。Chrome 合成文档回归在返回后下一帧写 312，基线被改回 260，修后保留 312。去掉延迟写入，保留布局提交时的一次同步写。Viewer 仍按文档句柄隔离。另跑两种 WK 样式的 long-reopen，800% 翻页约 10 ms 后重开，新句柄均停在 9999、蓝色，无旧错误。该测试验证同一文件换句柄，Chrome 另有跨文档标签测试。

### 记录和限制

* `started.jsonl`、`identity.jsonl`、`runs.jsonl` 对应进程和二进制，`.log` 是原始流，`.recv` 为接收时标。每击先写 start，WK 按实际按钮递增，landing 携带显式 id，结束即清除归属。准备、定位和后续 stress 的 WK turn 为 0。旧日志用倍率、轮次和目标复原槽位。重复 landing 保留原值与行号并失败，缺失、null、在途和未起击分别处理。原生 turn 是收到按钮时的归属，跨端同毫秒不能强定先后。
* `ledger/turns.csv` 逐击记录初末读数、首偏移事件种类、WK 序号和距同步时差。`ledger/*.jsonl` 可按 WK seq 回查写入前后、scroll、frame、visibility、RO、end 和原生窗口通知。anchor 和 offset 由固定万页几何反算，单位为页号和距页顶 CSS px，并非读取 React 私有状态。DOM 未挂载时 inset 为空，同步写入时 DOM 可能仍是上一帧。`processes.json` 保留时钟、丢包和失败汇总。
* 正控各自独立记账。滚轮为前两击通过、第三击失败、九击未执行，+9 为前十一击通过、第十二击失败。早期在屏外中心投递局部滚轮没有 WK wheel 记录，改在自有窗口实际露出的边缘命中才得到有效正控。没有全局输入、实际触控板或用户前台交互测试。
* 保留所有尝试，完整批次以外的 hide timing 失败没有计入通过数。期间有 50–80 ms 的首个 hidden 延迟，超过 48 ms，即使落点正确也失败。初次位置试探因副屏 DPR 1 或完全遮挡未进入有效测试。后台壳使用非 key、鼠标穿透、私密 WK 窗口，仅在主屏左缘露出 2 px，真实调用 window.hide/show，分别记录 NSWindow 遮挡和 WK visibilitychange。正常桌面版不链接观测代码。

## 离线复跑

要求已缓存的锁定依赖、PDFium 8179、可见且解锁的 DPR 2 主屏、左侧空边和允许动画。使用全新隔离工作树，勿用 `--units` 或 `--paper` 重写源样本。生成万页样本一次后，在测试前后分别对 `tests/**/*.pdf` 和 `target/reader-long.pdf` 比较 SHA-256 与 `stat().st_mtime_ns`。如下在仓库根运行。

```sh
export CARGO_NET_OFFLINE=true npm_config_offline=true npm_config_audit=false
npm ci --no-fund
node tests/reader-fixtures.mjs
npm run build
cargo build --locked --release -p pdfx-pdf-worker
cargo build --locked -p pdfx --features reader-trace
out=$(mktemp -d "$PWD/target/s5.XXXXXX")
cp target/debug/pdfx target/release/pdfx-pdf-worker "$out/"
python3 -B tests/reader_trace.py "$out/primary" "$out/pdfx" --scroll --until $(($(date +%s)+210))
python3 -B tests/trace_ledger.py "$out/primary" "$out/primary/plan" "$out/replay"
node tests/check-reader-trace.mjs
python3 -B tests/test_trace_ledger.py -v
npm test -- tests/reader.test.ts tests/citation-portal-browser.test.mjs
```

`--scroll` 仅给上述 reader-trace 二进制使用。原双壳前台计划仍按 [05](05-pdfium-reader.md) 的独占条件执行。附加局部正控使用相同二进制，各预期退出 1，须检查 positive 和原始流，不能把任意失败当成正控。

```sh
PYTHONPATH=tests python3 -B - "$out" <<'PY'
from pathlib import Path
import sys, time
from reader_trace import replay, run, sha
exe = Path(sys.argv[1]) / "pdfx"
d = exe.parent / "controls"
d.mkdir()
hashes = {p: sha(p) for p in (exe, exe.with_name("pdfx-pdf-worker"))}
plan = d / "plan"
plan.write_text("s5-wheel-hide-WhenScrolling\ns5-offset-hide-WhenScrolling\n")
try:
    for case in plan.read_text().splitlines():
        run(d, case, exe, hashes, time.time()+120)
finally:
    results = replay(d, plan, d / "ledger")
assert all(r["positive"] for r in results)
PY
PDFX_TRACE_BACKGROUND=1 PDFX_SMOKE_FIXTURE=long-reopen "$out/pdfx" -AppleShowScrollBars Always
```

## 本次核验索引

本地隔离输出在 `target/s5/evidence/`，不提交二进制或缓存。以 `pre/check/turns.csv` 与 `confirm/ledger/turns.csv` 作对照。前者用随交付脚本重新核账，`diagnostic-only.patch` 仅记录当时对基线测试壳的增量。两版 release worker 的 SHA-256 均为 `b68d4d722b68e2edcd8e53da832b58bb1976e253bc184dfdcfe401153f90ef8f`。最终观测壳 `9c1077e0009cc92781e67db23a50ed55affd3010a3c16387d104cfcc997c04b1` 对应 `confirm` 和 `controls`，后者还含两个可见进程 24/24 正常点击。局部滚轮首异位为 WK seq 86，距 sync 722 ms，+9 正控为 seq 217，距 sync 702 ms。两者均由账本判为阳性。初始脚本 `left` 为两进程各 6 击通过、6 击未执行，classic 12 击均未执行。

`before.json` 覆盖 31 份仓内源 PDF，`baseline.json` 加上生成的万页样本。基线实测后、专项后和门禁后 32 份 SHA-256、纳秒 mtime 全相同。Cargo 在 target 内另生成 A1、A2、B，生成后另行留档。八项离线命令见 `gates/results`。fmt、Clippy、Cargo 测试、npm ci、typecheck、npm test、build 和 Tauri no-bundle 最终退出码全 0。Rust 177 通过、0 失败、5 忽略。前端首次 157 通过、1 失败（Chrome teardown watchdog），保持参数和阈值全量重跑 158 通过、0 失败、0 忽略。另验 Python 账本 7 项、Node 合成回放、独立 reader-smoke 构建及 reader-trace Clippy。

## R2　测试前置复核

开发方 Elon，R1 独审人 Jeff。父提交 `26ef982b181304e9665f2d05b9a10a7b03eda43b`。本轮只改烟测、合成回归与本文。以下结果与前文 R1 可见桌面批次分开核算。

### 宽度变化与绘制代次

折叠侧栏后，DOM 已为 1120 或 1103 px，ResizeObserver 的测量仍可能尚未提交。旧布局的 zoom 和 renderZoom 也可以完全相等。R1 实窗 12 个 long-hide 进程中，classic 一次在 step 0 记录 81.372549% 后立即失败，另一次记录同一旧值却继续运行。两次都没能及时取得完整父子进程身份，保留日志并单列。旧脚本在日志 IPC 返回后重读倍率，读数可能已经变化。另 10 个进程首条记录符合实宽。两种宽度的可控回放都重现了旧脚本的提前失败。

现在沿用 full width 的 18 秒预算与 40 ms 轮询。以实测 clientWidth 为 W，万页要求两种倍率同时符合 z = (W − 40) / 816，逻辑高度符合 (1056z + 20) × 10000 + 20，折叠前后的绘制代次递增且第 1 页中心有同代不透明画布。随后 step 0 重新计算，保留横向溢出、五次放大、独立 329% 和 800% 检查。日志和断言共享当次快照。旋转样本也等待新适宽与新画布。

`node tests/check-reader-trace.mjs` 用虚拟时钟运行实际注入脚本。模拟宽度先更新，第 120 ms 才交付测量，第 200、240、280 ms 依次更新渲染倍率、代次与画布。两个正例在 280 ms 各记录一次 step 0。回调永不交付、倍率错误、高度错误、渲染落后、代次不变、画布过期各两例，均在 18000 ms 失败，零条 step 0、零次放大。该回放只测前置。

### 旋转倍率与阅读点

最宽裁剪框旋转后为 240 pt，换算为 320 CSS px。以 (W − 40) / 320 得适宽，用该精确值除以 1.2 得缩小值。分别核验 zoom、renderZoom，仅对工具栏显示取整。保留红标、卸载、页码、手势和阅读点断言，包括严格小于 1.25 CSS px 的阈值。

| 进程参数 | W | 适宽 → 缩小实测 | 显示 | 后续首败 |
| --- | ---: | --- | --- | --- |
| WhenScrolling | 1120 | 337.5% → 281.25% | 338% → 281% | 第 4 页 last fit 相差 1.375 px |
| Always | 1103 | 332.1875% → 276.822917% | 332% → 277% | 第 4 页 bottom fit 相差 8 px |

overlay 在 R1 已有同一偏差。100% 时理想位置 1071.4074，读回 1071，按读回中心投回适宽为 3240.625，实际 3242，与保留取整前阅读点的行为相符。classic 的 R1 硬编码适宽检查会提前终止。R2 在 800% 回适宽时可视高度由 621 变为 638，底部上限 3183，实际 3175。记录可确认偏差和尺寸变化，不能仅凭末值认定内部事件顺序。两项均按原断言失败，后续未执行，不改生产代码或放宽阈值。

### R2 实测与复跑

2026-12-28，macOS arm64、1120 × 760、DPR 2。重新构建 reader-trace，使用非激活、鼠标穿透的后台真 WKWebView。每次只传进程级滚动条参数。主屏锁定且息屏，允许读取布局、绘制和翻页结果，窗口无法满足 long-hide 首击前的可见性条件。下表只列最终壳，按 overlay / classic 顺序交替启动。每个 PID 都有独立日志与父子身份校验。

| 夹具 | overlay PID | classic PID | 执行结果 |
| --- | --- | --- | --- |
| long-hide | 49548、49643、49690、49750、49785、49815 | 49560、49659、49731、49770、49802、49910 | step 0–5 均通过，0 次提前失败。12 个进程因不可见退出 1。隐藏点击启动 0、通过 0、失败 0、未运行 144 |
| rotations | 49521、49580、49671 | 49535、49611、49681 | 适宽与缩小均通过，阅读点各 3 次失败，6 个进程退出 1 |
| long | 49989、50105、50245 | 50030、50135、50269 | 无隐藏，独立 329% 和 800% 各 12 次翻页，24/24 通过，6 个进程退出 0 |

万页 overlay 实测 132.352941% → 329.336471%，classic 为 130.269608% → 324.152471%。PID 49548 在第 299 ms 读到 1120 px 搭配两个 83.455882%，第 422 ms 等到新绘制。PID 49750 也出现相同旧值，退出时另有一条 `broken reply`，位于可见性失败和 TRACE_END 之后。PID 49560 首次取身份过早，在首屏日志处重取成功。中间壳另记录到 1103 px 搭配两个 81.372549%，随后正常进入 step 0。此次没有验证可见窗口的真实隐藏恢复或后续 stress。不能以普通翻页代替。

先按前文构建壳，已有万页夹具时跳过生成命令。下列命令沿用 `$out`，每次新建目录，保留所有退出码。仅在解锁亮屏且满足前文条件时复跑完整显隐。逐击核账用前文的 `reader_trace.py --scroll` 与 `trace_ledger.py`。

```sh
node tests/check-reader-trace.mjs
python3 -B tests/test_trace_ledger.py -v
runs=$(mktemp -d "$out/r2.XXXXXX")
for round in 1 2 3 4 5 6; do
  for fixture in rotations long-hide long; do
    if [ "$fixture" != long-hide ] && [ "$round" -gt 3 ]; then continue; fi
    for style in WhenScrolling Always; do
      log="$runs/$round-$fixture-$style.log"
      rc=0
      (
        unset PDFX_READER_TRACE
        if [ "$fixture" = long-hide ]; then export PDFX_READER_TRACE=observe; fi
        PDFX_TRACE_BACKGROUND=1 PDFX_SMOKE_FIXTURE="$fixture" "$out/pdfx" -AppleShowScrollBars "$style"
      ) >"$log" 2>&1 || rc=$?
      printf '%s %s\n' "$log" "$rc" >>"$runs/exits"
    done
  done
done
```

本轮本地证据在 `target/s5-r2/evidence/`。用 `processes.csv` 区分 R1、探针、中间壳和 R2，`*Final*/` 对应最终壳。Python 账本 7/7。最终八项离线门禁退出码均为 0，Rust 177 通过、5 忽略，前端 158 通过。早期 npm test 重复发现临时副本，310 通过、6 失败，移出重复副本后全量重跑通过。

31 份源 PDF 和万页夹具各次 SHA-256、纳秒 mtime 均一致。首轮 Cargo 测试从源码副本运行却复用原 target 编译缓存，旧二进制将 A1、A2、B 三份已有生成物写回原 target。三份哈希未变，mtime 改变。保留 `after_rust.json` 与 `mtime-repair.log`，仅恢复三份时间戳。随后改用独立源码副本和全新 CARGO_TARGET_DIR，复跑前后 35 份哈希和纳秒时间戳均一致。复跑者须将源码副本放在前端测试发现范围外，并使用全新编译目录。

## R2 续修　旋转样本的两个阅读点偏差

父提交 `4ec027a80271568e4475bbf1330650c5419e0b21`。开发 Elon，独审 Jeff。保留上节首次 R2 的结果与夹具事件。下文仅统计续修。在源码副本中给测量、输入、布局、scrollTo、读回、锚点保存、重绘和落点同步编号，缓存在内存中，结束时导出。最终壳不含这些探针。两次首败均在新代画布可读后仍存在，增加等待不能解决。

### overlay　测试把中间物理位置当成了逻辑锚点

宽 1120、高 638 时，适宽 3.375。四页交替为 320、240、320、240 CSS px 的基准高度。算上间隔和两端留白，适宽总高 3880，第 4 页起点 3050，高 810。800% 切至适宽，原中心超出可达范围，钳制到 3242 后以 (3242 + 319 − 3050) / 810 = 511 / 810 为锚点。

* 基线 PID 67756，序号 60–62。在 100% 时短页使用端部填充，末页起点 1239，理想位置 1239 + 240 × 511 / 810 − 319 = 1071.407407，实写 1071，保存的比例仍为 511 / 810。序号 69–78 重新适宽，投影和读回均为 3242，绘制代次 6 → 7。
* 旧检查从量化后的 1071 再算比例 151 / 240，得到 3240.625，误报 1.375。现按固定旋转样本的几何、实测视口高度和明确的底部边界独立计算期望。100% 中间步和回投使用同一个初始锚点，同时检查 scrollTop、DOM 页顶与水平位置，阈值仍严格小于 1.25 CSS px。这个偏差不需要改变产品的亚像素保留行为。

### classic　旧高度覆盖了已钳制的锚点

宽 1103，适宽 3.321875。基线 PID 67861 的同步顺序如下，时间相对页面时钟。

| 序号 | 时间 ms | 观测 |
| --- | ---: | --- |
| 49–53 | 522 | 800% 主动到底，top 8439，高 621，点击适宽前保存第 4 页比例 0.8486979167 |
| 54–57 | 523 | 横滚条已消失，DOM 高 638，top 已钳到 3183，布局仍用 621。旧投影 3199.5 超界，读回 3183 时按旧高度写入比例 0.6149263092 |
| 58–65 | 540–542 | scroll、ResizeObserver 均测到 638。用错误比例重投得到 3174.5，写入 3175，距真实下界 8 px |
| 66–69 | 572–646 | 无新的滚动输入，绘制代次 4 → 5，最终仍为 3175 |

生产改动只在 Reader 的布局提交中增加高度一致性检查。非零实高与布局高度不一致时，先用实高重建布局，保留变更前的阅读点，不提交这次过期投影。原零尺寸保护、可达中心的亚像素保留、上下界裁剪与主动滚动逻辑不变。修后 PID 80736 序号 51–61 先检测到高度差，仍以比例 0.8486979167 在 638 高度投影。精确下界 3820.5 − 638 = 3182.5，物理读回 3183，保存比例 0.6249608028。随后 scroll 与 RO 均保持 3183，新画布落点偏差为 0。

### 回归与反证

* `npm test -- tests/reader.test.ts tests/citation-portal-browser.test.mjs` 运行两项新增覆盖。单测验证 100% 物理取整、保留锚点和新的 2 px 主动滚动。Chrome 使用真实 Reader、合成 IPC 与受控 CSS，在同次变倍提交中切换 621 / 638 高度，旧代码偏差 8、修后通过。该测试模拟滚动条几何。
* 真实 WK 另在独立负例壳中，于 `preserve` 的 `await landed(n, old)` 之后、采样之前，仅对 overlay 的 last fit 注入 `el.scrollTop -= 2`，仅对 classic 的 bottom fit 注入 `el.scrollTop -= 8`。实测 3242 → 3240、3183 → 3175，均触发原阅读点检查并退出 1。原始日志与可复跑的副本注入脚本见 `target/s5-r3/evidence/neg/` 和 `scripts/negative.py`。上述扰动不在交付壳内。

### 续修最终壳实测

同一轮次顺序为 WhenScrolling / Always，每项启动全新进程。表内为 PID（退出码）。−15 表示外层 100 秒进程看门狗终止，不能当作烟测通过。

| 轮次 | rotations | long-hide | long |
| --- | --- | --- | --- |
| 1 | 98351（0）、98709（0） | 98903（1）、98929（1） | 98968（0）、99328（0） |
| 2 | 99571（0）、99861（0） | 1062（1）、1580（1） | 2052（−15）、14495（0） |
| 3 | 15121（0）、16572（0） | 17469（1）、17515（−15） | 23247（0）、25794（0） |
| 4 | 26865（1）、29468（0） | 未计划 | 29938（0）、29997（0） |
| 5 | 31735（0）、31871（0） | 未计划 | 未计划 |

* rotations 两种模式最后一轮各 16 次位置检查和最后翻页全部完成。所有 10 次进程均通过两个目标落点，原 1.375 / 8 px 处均回到 0，9 次全程通过。PID 98351 未采到子进程身份，单列，另有 8 次全程通过且身份齐全。PID 26865 完成 8 次位置检查后在第 3 页 near end actual 等待 final zoom 超时，top 852、显示 100%，相邻日志接收间隔 26.54 秒。无证据确定停顿原因。第 5 轮原参数复跑。全部完成的轮次中，overlay 与 classic 单步纵向最大偏差分别为 0.489、1.000 CSS px。
* 所有万页进程的 step 0–5 均完整。long 7 个进程完整通过，329% 和 800% 共确认 28 次翻页。PID 2052 仅收到 329% 的两个 turn to 事件，未收到落点汇总，整轮不计通过。第 3、4 轮两模式均完整通过。
* 所有最终进程启动前均观测到主屏锁定、息屏、DPR 2。long-hide 5 次在可见性检查退出，PID 17515 在初次到底后停顿，未出现 start，缺 TRACE_END，账本标记不完整。共计划 72 击，启动 0、通过 0、失败 0、未运行 72。显隐与后续 stress 仍需解锁亮屏复测，不以普通翻页代替。

续修集中证据为 `target/s5-r3/evidence/`。各批使用独立源码副本和全新编译、缓存、样本输出目录，仅从离线依赖包填充缓存。先核对副本源样本，新建万页夹具一次，禁止在已有夹具目录运行生成命令。按前文复跑，另可运行 `python3 reconcile.py` 重核附报目录中的原始流。八项离线门禁首次均退出 0，Rust 177 通过、0 失败、5 忽略，前端 160 通过、0 失败、0 忽略。延迟回调 14 项、Python 账本 7 项均通过。续修前后原树 135 份 PDF 含此前所有生成物的 SHA-256、纳秒 mtime 均相同，未写入或恢复它们的时间戳。
