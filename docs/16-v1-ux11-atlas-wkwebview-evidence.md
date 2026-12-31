# v1.0-UX-11 Atlas and WKWebView evidence

## Atlas pages 1–4 geometry

Source is the read-only Atlas `2612.12474v1` PDF identified by SHA-256 `453c9179c1fc677dc9ea9362816830e16a3cbb9ee3715fced5396a1ebe8d4bfe`. The worker returned 13, 16, 13, and 15 translation blocks for pages 1–4, for 57 blocks total. The pre-fix run rendered the production component from `980ee16dd2e72d35a94d57785748c0e988074ed0`, and the post-fix run rendered the same fixture from `114f8ee26468c86571bf56cdc40dd736127544df`.

The page coordinate scale was 96/72 CSS pixels per PDF point, giving 816 × 1056 CSS pixels per page. `origInkLeft` and `origInkRight` are the union of every real worker `line` ink bound. The comparison target is that union clamped to the worker-provided safe interval. `pre` is the actual old-component DOM box. `post` is the current `.page-flow-text` DOM box for flow blocks, or the union of per-line text spans for the one spanning author block that remains in the existing `page-single` path.

Post-fix maximum absolute delta against the clamped true ink target is **0.164 CSS px** across all 57 blocks. The largest pre-fix absolute delta is **80.42 CSS px**, caused by the old flow right edge reaching the safe column or page edge. The post-fix left-column text never exceeded its safe right edge, and the minimum measured gap between any left-column post right and right-column post left was **28.12 CSS px**. The maximum right-column post right edge was **739.98 CSS px** while the page right edge was **816.00 CSS px**, leaving **76.02 CSS px** of right margin. No measured flow entered the center gutter or the right page margin.

The table includes every paragraph. Values are CSS pixels rounded to two decimals. `ΔL/ΔR/ΔW` are post minus the clamped true-ink target.

| pg | ord | class | mode | orig L | orig R | orig W | pre L | pre R | pre W | post L | post R | post W | ΔL | ΔR | ΔW |
|---:|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 1 | title/abstract | flow | 111.37 | 704.48 | 593.11 | 111.36 | 704.47 | 593.11 | 111.36 | 704.47 | 593.11 | -0.01 | -0.01 | -0.00 |
| 1 | 2 | title/abstract | single | 98.60 | 718.26 | 619.66 | 98.77 | 718.20 | 619.44 | 98.77 | 718.20 | 619.44 | +0.16 | +0.15 | -0.01 |
| 1 | 3 | title/abstract | flow | 138.82 | 678.48 | 539.66 | 138.81 | 678.47 | 539.66 | 138.81 | 678.47 | 539.66 | -0.01 | -0.01 | -0.01 |
| 1 | 4 | title/abstract | flow | 86.07 | 731.02 | 644.95 | 86.06 | 731.00 | 644.94 | 86.06 | 731.00 | 644.94 | -0.01 | -0.02 | -0.01 |
| 1 | 5 | title/abstract | flow | 376.74 | 438.15 | 61.41 | 375.00 | 408.16 | 33.16 | 376.73 | 408.14 | 31.41 | -0.01 | -0.02 | -0.01 |
| 1 | 6 | title/abstract | flow | 109.12 | 706.20 | 597.08 | 109.11 | 706.19 | 597.08 | 109.11 | 706.19 | 597.08 | -0.01 | -0.01 | -0.00 |
| 1 | 7 | title/abstract | flow | 205.99 | 265.14 | 59.15 | 204.00 | 267.00 | 63.00 | 205.98 | 265.12 | 59.14 | -0.00 | -0.02 | -0.01 |
| 1 | 8 | title/abstract | flow | 77.01 | 394.91 | 317.90 | 75.00 | 408.16 | 333.16 | 77.00 | 394.89 | 317.89 | -0.01 | -0.01 | -0.01 |
| 1 | 9 | title/abstract | flow | 112.68 | 386.99 | 274.31 | 111.12 | 388.98 | 277.86 | 112.67 | 386.97 | 274.30 | -0.01 | -0.02 | -0.01 |
| 1 | 10 | title/abstract | flow | 424.04 | 525.18 | 101.14 | 422.00 | 527.00 | 105.00 | 424.03 | 525.17 | 101.14 | -0.00 | -0.01 | -0.00 |
| 1 | 11 | title/abstract | flow | 423.07 | 739.58 | 316.51 | 421.00 | 816.00 | 395.00 | 423.06 | 739.56 | 316.50 | -0.00 | -0.02 | -0.01 |
| 1 | 12 | title/abstract | flow | 422.92 | 739.55 | 316.62 | 421.00 | 816.00 | 395.00 | 422.92 | 739.53 | 316.61 | -0.00 | -0.02 | -0.01 |
| 1 | 13 | title/abstract | flow | 422.72 | 739.43 | 316.71 | 421.00 | 816.00 | 395.00 | 422.70 | 739.41 | 316.70 | -0.02 | -0.02 | -0.01 |
| 2 | 1 | left column | flow | 77.93 | 392.44 | 314.52 | 76.00 | 411.78 | 335.78 | 77.92 | 392.44 | 314.52 | -0.00 | -0.00 | -0.00 |
| 2 | 2 | left column | flow | 77.72 | 394.42 | 316.70 | 76.00 | 411.78 | 335.78 | 77.72 | 394.41 | 316.69 | -0.00 | -0.02 | -0.02 |
| 2 | 3 | left column | flow | 76.03 | 394.56 | 318.53 | 74.00 | 411.78 | 337.78 | 76.03 | 394.55 | 318.52 | -0.00 | -0.01 | -0.01 |
| 2 | 4 | left column | flow | 78.21 | 394.55 | 316.34 | 76.00 | 411.78 | 335.78 | 78.20 | 394.53 | 316.33 | -0.01 | -0.02 | -0.01 |
| 2 | 5 | left column | flow | 78.07 | 393.91 | 315.85 | 76.00 | 411.78 | 335.78 | 78.06 | 393.91 | 315.84 | -0.00 | -0.01 | -0.00 |
| 2 | 6 | left column | flow | 78.17 | 394.58 | 316.40 | 76.00 | 411.78 | 335.78 | 78.17 | 394.56 | 316.39 | -0.00 | -0.01 | -0.01 |
| 2 | 7 | left column | flow | 78.17 | 392.88 | 314.71 | 76.00 | 411.78 | 335.78 | 78.17 | 392.88 | 314.70 | -0.00 | -0.01 | -0.00 |
| 2 | 8 | left column | flow | 77.70 | 394.61 | 316.91 | 76.00 | 411.78 | 335.78 | 77.69 | 394.59 | 316.91 | -0.01 | -0.02 | -0.01 |
| 2 | 9 | left column | flow | 78.27 | 185.21 | 106.94 | 76.00 | 187.00 | 111.00 | 78.27 | 185.20 | 106.94 | -0.01 | -0.01 | -0.01 |
| 2 | 10 | left column | flow | 77.44 | 394.58 | 317.14 | 75.00 | 411.78 | 336.78 | 77.44 | 394.56 | 317.12 | -0.00 | -0.02 | -0.01 |
| 2 | 11 | left column | flow | 78.21 | 392.89 | 314.68 | 76.00 | 395.00 | 319.00 | 78.20 | 392.88 | 314.67 | -0.01 | -0.01 | -0.01 |
| 2 | 12 | right column | flow | 422.80 | 738.94 | 316.14 | 421.00 | 816.00 | 395.00 | 422.80 | 738.94 | 316.14 | -0.00 | -0.01 | -0.00 |
| 2 | 13 | right column | flow | 422.72 | 739.43 | 316.71 | 421.00 | 816.00 | 395.00 | 422.72 | 739.42 | 316.70 | -0.01 | -0.01 | -0.00 |
| 2 | 14 | right column | flow | 422.72 | 739.58 | 316.86 | 421.00 | 816.00 | 395.00 | 422.72 | 739.56 | 316.84 | -0.01 | -0.02 | -0.01 |
| 2 | 15 | right column | flow | 422.93 | 739.58 | 316.66 | 421.00 | 816.00 | 395.00 | 422.92 | 739.58 | 316.66 | -0.00 | -0.00 | -0.00 |
| 2 | 16 | right column | flow | 422.80 | 739.99 | 317.20 | 421.00 | 816.00 | 395.00 | 422.80 | 739.98 | 317.19 | -0.00 | -0.01 | -0.01 |
| 3 | 1 | Figure 2 caption | flow | 78.14 | 393.02 | 314.87 | 76.00 | 408.66 | 332.66 | 78.14 | 393.00 | 314.86 | -0.00 | -0.02 | -0.01 |
| 3 | 2 | left column | flow | 78.26 | 365.08 | 286.83 | 76.00 | 367.00 | 291.00 | 78.25 | 365.08 | 286.83 | -0.01 | -0.01 | -0.00 |
| 3 | 3 | left column | flow | 77.44 | 394.33 | 316.89 | 75.00 | 408.66 | 333.66 | 77.44 | 394.31 | 316.88 | -0.01 | -0.02 | -0.01 |
| 3 | 4 | left column | flow | 78.23 | 253.97 | 175.74 | 76.00 | 256.00 | 180.00 | 78.22 | 253.95 | 175.73 | -0.02 | -0.02 | -0.00 |
| 3 | 5 | left column | flow | 77.72 | 393.95 | 316.23 | 76.00 | 408.66 | 332.66 | 77.70 | 393.92 | 316.22 | -0.01 | -0.02 | -0.01 |
| 3 | 6 | left column | flow | 77.64 | 394.41 | 316.77 | 76.00 | 408.66 | 332.66 | 77.64 | 394.39 | 316.75 | -0.00 | -0.02 | -0.02 |
| 3 | 7 | left column | flow | 78.16 | 394.39 | 316.23 | 76.00 | 408.66 | 332.66 | 78.16 | 394.38 | 316.22 | -0.00 | -0.02 | -0.01 |
| 3 | 8 | left column | flow | 77.72 | 394.58 | 316.86 | 76.00 | 408.66 | 332.66 | 77.70 | 394.56 | 316.86 | -0.02 | -0.02 | -0.00 |
| 3 | 9 | Figure 3 caption | flow | 423.14 | 737.90 | 314.76 | 421.00 | 816.00 | 395.00 | 423.14 | 737.89 | 314.75 | -0.00 | -0.01 | -0.01 |
| 3 | 10 | right column | flow | 423.04 | 737.89 | 314.85 | 421.00 | 816.00 | 395.00 | 423.03 | 737.88 | 314.84 | -0.01 | -0.01 | -0.00 |
| 3 | 11 | right column | flow | 423.04 | 738.39 | 315.35 | 421.00 | 816.00 | 395.00 | 423.03 | 738.38 | 315.34 | -0.01 | -0.02 | -0.01 |
| 3 | 12 | right column | flow | 422.80 | 738.93 | 316.13 | 421.00 | 816.00 | 395.00 | 422.78 | 738.91 | 316.12 | -0.01 | -0.02 | -0.01 |
| 3 | 13 | right column | flow | 423.04 | 739.56 | 316.52 | 421.00 | 816.00 | 395.00 | 423.03 | 739.53 | 316.50 | -0.01 | -0.02 | -0.02 |
| 4 | 1 | left column | flow | 77.93 | 394.41 | 316.48 | 76.00 | 411.78 | 335.78 | 77.92 | 394.39 | 316.47 | -0.01 | -0.02 | -0.01 |
| 4 | 2 | left column | flow | 78.07 | 394.58 | 316.51 | 76.00 | 411.78 | 335.78 | 78.06 | 394.56 | 316.50 | -0.00 | -0.02 | -0.01 |
| 4 | 3 | left column | flow | 78.23 | 251.03 | 172.80 | 76.00 | 253.00 | 177.00 | 78.22 | 251.02 | 172.80 | -0.02 | -0.02 | -0.00 |
| 4 | 4 | left column | flow | 77.72 | 394.56 | 316.83 | 76.00 | 411.78 | 335.78 | 77.72 | 394.55 | 316.83 | -0.01 | -0.01 | -0.00 |
| 4 | 5 | left column | flow | 78.17 | 394.39 | 316.21 | 76.00 | 411.78 | 335.78 | 78.17 | 394.38 | 316.20 | -0.00 | -0.01 | -0.01 |
| 4 | 6 | left column | flow | 77.81 | 393.92 | 316.11 | 76.00 | 411.78 | 335.78 | 77.80 | 393.91 | 316.11 | -0.01 | -0.01 | -0.00 |
| 4 | 7 | left column | flow | 78.12 | 392.80 | 314.68 | 76.00 | 411.78 | 335.78 | 78.11 | 392.78 | 314.67 | -0.01 | -0.02 | -0.01 |
| 4 | 8 | left column | flow | 78.21 | 393.20 | 314.99 | 76.00 | 411.78 | 335.78 | 78.20 | 393.19 | 314.98 | -0.01 | -0.01 | -0.00 |
| 4 | 9 | left column | flow | 78.18 | 394.56 | 316.38 | 76.00 | 411.78 | 335.78 | 78.17 | 394.55 | 316.38 | -0.01 | -0.01 | -0.00 |
| 4 | 10 | right column | flow | 423.04 | 737.61 | 314.58 | 421.00 | 816.00 | 395.00 | 423.03 | 737.59 | 314.56 | -0.01 | -0.02 | -0.01 |
| 4 | 11 | right column | flow | 422.96 | 739.57 | 316.61 | 421.00 | 816.00 | 395.00 | 422.95 | 739.56 | 316.61 | -0.01 | -0.01 | -0.00 |
| 4 | 12 | right column | flow | 423.07 | 738.26 | 315.19 | 421.00 | 816.00 | 395.00 | 423.06 | 738.25 | 315.19 | -0.00 | -0.01 | -0.00 |
| 4 | 13 | right column | flow | 422.98 | 737.71 | 314.73 | 421.00 | 816.00 | 395.00 | 422.97 | 737.69 | 314.72 | -0.01 | -0.03 | -0.01 |
| 4 | 14 | right column | flow | 423.23 | 673.81 | 250.58 | 421.00 | 676.00 | 255.00 | 423.22 | 673.80 | 250.58 | -0.02 | -0.02 | -0.00 |
| 4 | 15 | right column | flow | 423.07 | 738.94 | 315.87 | 421.00 | 816.00 | 395.00 | 423.06 | 738.92 | 315.86 | -0.01 | -0.02 | -0.01 |

The old and new source geometry was also checked directly. In the old component, a multi-line justified block used `safeRight` as its flow right edge. In the new component, the flow edge follows the union of real line ink and remains clamped to the safe interval. Figure 2 is page 3 ordinal 1, and Figure 3 is page 3 ordinal 9. Page 1 ordinals 1–4 and 6–13 cover the single-column title and abstract region. Pages 2–4 contain both left and right column paragraphs.

## WKWebView/WebKit production CSS evidence

The fixture imports the production `src/reader/PageTranslation` and `src/reader/translate.css` and was loaded into a real macOS `WKWebView`, with the helper executable using AppKit/WebKit and a visible borderless window. The source CSS SHA-256 was `dd42b26bd7653641af1d32dc90c609046eeed9089e696c709ef9572eee045e8d`. The run was performed with the page served from a local HTTP origin so WebKit loaded the same CSS and bundled component without file-origin restrictions.

Recorded WebKit environment

- macOS `27.3` (build `26C62`)
- User agent `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`
- WebKit user-agent engine token `AppleWebKit/605.1.15`
- `devicePixelRatio = 2`
- `document.fonts.status = loaded`
- Production computed font `26.4px / 34.848px system-ui, sans-serif`

The WebKit run exercised four blocks. The pure Chinese block produced three text rows with the first two rows at `left=81.59, right=734.39` and the last row at `left=81.59, right=521.50`. The mixed Chinese/English block produced first row `81.59–734.39` and last row `81.59–686.30`. Both blocks reported `text-align: justify` and `text-align-last: left`.

The KaTeX block kept both `.katex` roots at `white-space: nowrap`, with formula rectangles remaining inside the flow box and `scrollWidth == clientWidth == 653`, `scrollHeight == clientHeight == 58`. The page-math block used `.page-math` with `white-space: nowrap` and the same zero-overflow metrics. No WebKit block had horizontal or vertical scroll overflow.

| block | rows | first non-last row right | last row left | text-align | text-align-last | formula white-space | overflow |
|---|---:|---:|---:|---|---|---|---|
| pure Chinese | 3 | 734.39 | 81.59 | justify | left | n/a | 0 |
| Chinese/English mixed | 2 | 734.39 | 81.59 | justify | left | n/a | 0 |
| KaTeX/page text | 5 measured rect rows | 734.39 for first text row | 81.59 for final text row | justify | left | nowrap | 0 |
| page-math fallback | 1 text row | n/a | 81.59 | justify | left | nowrap | 0 |

The KaTeX DOM contained two `.katex` roots, each with `white-space: nowrap`. The page-math DOM contained one `.page-math` root with `white-space: nowrap`. Formula rectangles were included in the overflow check.

## Diagnostic decisions and limits

- The Atlas geometry table uses the real PDF worker output for every page and line. The fixture supplies a deterministic white page surface to make `paperColors` stable while measuring layout boxes, which isolates geometry from PDF raster antialiasing. It does not change worker line coordinates or safe intervals.
- The author credit block on page 1 has `columnId=255` and remains on the existing per-line `page-single` path. Its table row uses the union of its actual child text spans. All other measured rows are `.page-flow-text` boxes.
- No product source, lockfile, paper library database, source PDF, brand asset, or current commit was changed by this evidence run. The temporary old-commit worktree and temporary diagnostic fixture are outside the repository deliverable.
