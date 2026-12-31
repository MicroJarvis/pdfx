# v1.0-UX-11 Atlas and WKWebView evidence

## R2 measurement on 2026-12-31

The rotation fix was measured on top of `b8a7be61b4ee46f1eae8073e52c5123455e1abde`. The source hashes below identify the tested implementation. Chrome rendered the updated component against the retained, read-only dump from the same release worker used for the baseline `980ee16dd2e72d35a94d57785748c0e988074ed0`. The source PDF was not reopened. **All 57 text boxes matched the column-clamped ink target within 1 CSS px.** The largest absolute error fell from 80.424 px to 0.164 px. Against the raw ink union, 56 of 57 passed. The exception is a short label on page 1, detailed below.

- The read-only Atlas `2612.12474v1` PDF had SHA-256 `453c9179c1fc677dc9ea9362816830e16a3cbb9ee3715fced5396a1ebe8d4bfe`. A fresh diagnostic cache and the worktree’s release `pdfx-pdf-worker` (SHA-256 `2e5c7d5a3b5c2a5278c472de54c92629966425e8a8d6422bf9bf719ff3ef14cc`) produced 13, 16, 13 and 15 blocks on pages 1–4. The 295 line rectangles, limits and column intervals came from the worker. The four-page JSON dump had SHA-256 `f53bedfd45b91cb57ae61409d41db434e897354eb5f6172219a028e856e20b83`.
- HeadlessChrome 148.0.7778.96 used DPR 1 and 816 × 1056 CSS px pages at 96/72 px per point. The probe waited for loaded fonts and three consecutive unchanged comparisons. It measured each DOM box relative to its own page. The 56 `.page-flow` boxes matched their `.page-flow-text` children exactly. Their maximum absolute left, right and width errors were 0.0155, 0.0267 and 0.0156 px.
- The fixture supplied an opaque white canvas for `paperColors` and deterministic translated text. It reused the complete `tests/fontfit-browser.jsx` strings for all 13 page 3 blocks and eight matching page 4 blocks. Other blocks used synthetic labels or prose. These measurements cover layout and mask bounds. They do not measure raster residuals or live translation quality.
- All 295 line boxes had a covering mask within 0.25 px. Horizontal and vertical scroll excess were zero. The largest DOM Range excursion was 0.015625 px on page 3, blocks 1 and 7, within the unchanged 0.25 px fit tolerance.

### Margins and column limits

Before the fix, 18 boxes reached the page edge at 816 px. After the fix the rightmost edge was 739.984 px, leaving 76.016 px. The spanning title ended at 704.469 px. All left- and right-column flow boxes stayed on their assigned side of the divider. Spanning boxes tracked their worker bounds within 0.03 px. The page 1 abstract is in the left column and the introduction is in the right column.

| Page | Rightmost left-column edge | Leftmost right-column edge | Gap | Remaining right page margin |
|---:|---:|---:|---:|---:|
| 1 | 408.141 | 422.703 | 14.562 | 76.438 |
| 2 | 394.594 | 422.719 | 28.125 | 76.016 |
| 3 | 394.562 | 422.781 | 28.219 | 76.469 |
| 4 | 394.562 | 422.953 | 28.391 | 76.438 |

The gap compares the horizontal extrema across the whole page, regardless of vertical position. Page 1 includes the centered label in block 5. Without that label, the gap between column contents is 27.813 px.

Two targets differ from the raw union. Page 1 block 2 spans three author lines with `columnId=255`. Its safe right is 718.049 px. The existing `page-single` path yielded a union of three child spans ending at 718.203 px. Page 1 block 5 has raw right 438.153 px, but the worker assigned it to column 0 with safe right 408.165 px. Its measured right was 408.141 px. That is 30.012 px inside the raw edge and its width is 30.003 px smaller than the raw width. The column clamp takes precedence for this label.

Block 5 is the centered, single-line institution label “World Labs”. Its ink crosses the divider, but spans only 7.53% of the page. The worker requires 34% for spanning lines and assigns this short line by its midpoint (407.448 px). The original safe interval was [0, 408.165]. The baseline already clamped its right edge to 408.156 px. The updated short translation rendered from 376.734 to 395.000 px within a 31 × 11 px client box with no scroll excess. No body or caption broke the 1 px raw-ink bound.

### Per-block comparison

Each triplet is **left / right / width** in CSS px. Raw ink uses the minimum line left and maximum line right. The target intersects that interval with `columnInterval`. Both pre and post values are measured DOM boxes. Δ is post minus target, calculated before rounding. Ordinals start at one.

| Page | Block | Class | Raw ink | Target | Pre 980ee16d | Post rotation fix | Δ |
|---:|---:|---|---|---|---|---|---|
| 1 | 1 | Spanning title | 111.372 / 704.483 / 593.110 | 111.372 / 704.483 / 593.110 | 111.359 / 704.469 / 593.109 | 111.359 / 704.469 / 593.109 | -0.013 / -0.014 / -0.001 |
| 1 | 2 | Authors (single spans) | 98.602 / 718.261 / 619.659 | 98.602 / 718.049 / 619.447 | 98.766 / 718.203 / 619.438 | 98.766 / 718.203 / 619.438 | +0.164 / +0.154 / -0.009 |
| 1 | 3 | Authors | 138.819 / 678.482 / 539.664 | 138.819 / 678.482 / 539.664 | 138.812 / 678.469 / 539.656 | 138.812 / 678.469 / 539.656 | -0.006 / -0.014 / -0.007 |
| 1 | 4 | Authors | 86.070 / 731.020 / 644.950 | 86.070 / 731.020 / 644.950 | 86.062 / 731.000 / 644.938 | 86.062 / 731.000 / 644.938 | -0.008 / -0.020 / -0.012 |
| 1 | 5 | Label (clamped) | 376.744 / 438.153 / 61.409 | 376.744 / 408.165 / 31.421 | 375.000 / 408.156 / 33.156 | 376.734 / 408.141 / 31.406 | -0.009 / -0.024 / -0.015 |
| 1 | 6 | Figure 1 caption | 109.118 / 706.197 / 597.079 | 109.118 / 706.197 / 597.079 | 109.109 / 706.188 / 597.078 | 109.109 / 706.188 / 597.078 | -0.009 / -0.009 / 0.000 |
| 1 | 7 | Abstract heading | 205.987 / 265.142 / 59.154 | 205.987 / 265.142 / 59.154 | 204.000 / 267.000 / 63.000 | 205.984 / 265.125 / 59.141 | -0.003 / -0.017 / -0.014 |
| 1 | 8 | Abstract (left) | 77.009 / 394.905 / 317.896 | 77.009 / 394.905 / 317.896 | 75.000 / 408.156 / 333.156 | 77.000 / 394.891 / 317.891 | -0.009 / -0.015 / -0.005 |
| 1 | 9 | Left note | 112.680 / 386.989 / 274.309 | 112.680 / 386.989 / 274.309 | 111.125 / 388.984 / 277.859 | 112.672 / 386.969 / 274.297 | -0.008 / -0.020 / -0.013 |
| 1 | 10 | Right heading | 424.036 / 525.177 / 101.141 | 424.036 / 525.177 / 101.141 | 422.000 / 527.000 / 105.000 | 424.031 / 525.172 / 101.141 | -0.005 / -0.005 / 0.000 |
| 1 | 11 | Right | 423.065 / 739.580 / 316.515 | 423.065 / 739.580 / 316.515 | 421.000 / 816.000 / 395.000 | 423.062 / 739.562 / 316.500 | -0.003 / -0.017 / -0.015 |
| 1 | 12 | Right | 422.924 / 739.549 / 316.624 | 422.924 / 739.549 / 316.624 | 421.000 / 816.000 / 395.000 | 422.922 / 739.531 / 316.609 | -0.002 / -0.017 / -0.015 |
| 1 | 13 | Right | 422.718 / 739.430 / 316.712 | 422.718 / 739.430 / 316.712 | 421.000 / 816.000 / 395.000 | 422.703 / 739.406 / 316.703 | -0.015 / -0.024 / -0.009 |
| 2 | 1 | Left | 77.925 / 392.442 / 314.516 | 77.925 / 392.442 / 314.516 | 76.000 / 411.781 / 335.781 | 77.922 / 392.438 / 314.516 | -0.004 / -0.004 / 0.000 |
| 2 | 2 | Left | 77.721 / 394.424 / 316.703 | 77.721 / 394.424 / 316.703 | 76.000 / 411.781 / 335.781 | 77.719 / 394.406 / 316.688 | -0.002 / -0.017 / -0.015 |
| 2 | 3 | Left | 76.033 / 394.559 / 318.525 | 76.033 / 394.559 / 318.525 | 74.000 / 411.781 / 337.781 | 76.031 / 394.547 / 318.516 | -0.002 / -0.012 / -0.010 |
| 2 | 4 | Left | 78.212 / 394.548 / 316.337 | 78.212 / 394.548 / 316.337 | 76.000 / 411.781 / 335.781 | 78.203 / 394.531 / 316.328 | -0.009 / -0.017 / -0.009 |
| 2 | 5 | Left | 78.066 / 393.912 / 315.846 | 78.066 / 393.912 / 315.846 | 76.000 / 411.781 / 335.781 | 78.062 / 393.906 / 315.844 | -0.003 / -0.005 / -0.002 |
| 2 | 6 | Left | 78.174 / 394.575 / 316.401 | 78.174 / 394.575 / 316.401 | 76.000 / 411.781 / 335.781 | 78.172 / 394.562 / 316.391 | -0.002 / -0.013 / -0.011 |
| 2 | 7 | Left | 78.173 / 392.881 / 314.708 | 78.173 / 392.881 / 314.708 | 76.000 / 411.781 / 335.781 | 78.172 / 392.875 / 314.703 | -0.001 / -0.006 / -0.005 |
| 2 | 8 | Left | 77.697 / 394.612 / 316.915 | 77.697 / 394.612 / 316.915 | 76.000 / 411.781 / 335.781 | 77.688 / 394.594 / 316.906 | -0.010 / -0.018 / -0.009 |
| 2 | 9 | Left | 78.271 / 185.214 / 106.943 | 78.271 / 185.214 / 106.943 | 76.000 / 187.000 / 111.000 | 78.266 / 185.203 / 106.938 | -0.005 / -0.011 / -0.006 |
| 2 | 10 | Left | 77.442 / 394.580 / 317.137 | 77.442 / 394.580 / 317.137 | 75.000 / 411.781 / 336.781 | 77.438 / 394.562 / 317.125 | -0.005 / -0.017 / -0.012 |
| 2 | 11 | Left | 78.208 / 392.887 / 314.679 | 78.208 / 392.887 / 314.679 | 76.000 / 395.000 / 319.000 | 78.203 / 392.875 / 314.672 | -0.005 / -0.012 / -0.007 |
| 2 | 12 | Right | 422.798 / 738.943 / 316.145 | 422.798 / 738.943 / 316.145 | 421.000 / 816.000 / 395.000 | 422.797 / 738.938 / 316.141 | -0.001 / -0.005 / -0.004 |
| 2 | 13 | Right | 422.725 / 739.432 / 316.707 | 422.725 / 739.432 / 316.707 | 421.000 / 816.000 / 395.000 | 422.719 / 739.422 / 316.703 | -0.006 / -0.010 / -0.004 |
| 2 | 14 | Right | 422.724 / 739.580 / 316.856 | 422.724 / 739.580 / 316.856 | 421.000 / 816.000 / 395.000 | 422.719 / 739.562 / 316.844 | -0.005 / -0.017 / -0.012 |
| 2 | 15 | Right | 422.925 / 739.582 / 316.656 | 422.925 / 739.582 / 316.656 | 421.000 / 816.000 / 395.000 | 422.922 / 739.578 / 316.656 | -0.004 / -0.004 / 0.000 |
| 2 | 16 | Right | 422.798 / 739.993 / 317.195 | 422.798 / 739.993 / 317.195 | 421.000 / 816.000 / 395.000 | 422.797 / 739.984 / 317.188 | -0.001 / -0.008 / -0.008 |
| 3 | 1 | Figure 2 caption | 78.145 / 393.018 / 314.873 | 78.145 / 393.018 / 314.873 | 76.000 / 408.656 / 332.656 | 78.141 / 393.000 / 314.859 | -0.004 / -0.018 / -0.014 |
| 3 | 2 | Left | 78.255 / 365.084 / 286.829 | 78.255 / 365.084 / 286.829 | 76.000 / 367.000 / 291.000 | 78.250 / 365.078 / 286.828 | -0.005 / -0.006 / -0.001 |
| 3 | 3 | Left | 77.443 / 394.329 / 316.886 | 77.443 / 394.329 / 316.886 | 75.000 / 408.656 / 333.656 | 77.438 / 394.312 / 316.875 | -0.006 / -0.017 / -0.011 |
| 3 | 4 | Left | 78.234 / 253.971 / 175.737 | 78.234 / 253.971 / 175.737 | 76.000 / 256.000 / 180.000 | 78.219 / 253.953 / 175.734 | -0.015 / -0.018 / -0.003 |
| 3 | 5 | Left | 77.717 / 393.946 / 316.230 | 77.717 / 393.946 / 316.230 | 76.000 / 408.656 / 332.656 | 77.703 / 393.922 / 316.219 | -0.013 / -0.024 / -0.011 |
| 3 | 6 | Left | 77.641 / 394.406 / 316.765 | 77.641 / 394.406 / 316.765 | 76.000 / 408.656 / 332.656 | 77.641 / 394.391 / 316.750 | -0.001 / -0.016 / -0.015 |
| 3 | 7 | Left | 78.161 / 394.390 / 316.230 | 78.161 / 394.390 / 316.230 | 76.000 / 408.656 / 332.656 | 78.156 / 394.375 / 316.219 | -0.004 / -0.015 / -0.011 |
| 3 | 8 | Left | 77.719 / 394.579 / 316.860 | 77.719 / 394.579 / 316.860 | 76.000 / 408.656 / 332.656 | 77.703 / 394.562 / 316.859 | -0.015 / -0.016 / -0.001 |
| 3 | 9 | Figure 3 caption | 423.141 / 737.897 / 314.756 | 423.141 / 737.897 / 314.756 | 421.000 / 816.000 / 395.000 | 423.141 / 737.891 / 314.750 | -0.001 / -0.006 / -0.006 |
| 3 | 10 | Right | 423.040 / 737.887 / 314.848 | 423.040 / 737.887 / 314.848 | 421.000 / 816.000 / 395.000 | 423.031 / 737.875 / 314.844 | -0.009 / -0.012 / -0.004 |
| 3 | 11 | Right | 423.039 / 738.392 / 315.353 | 423.039 / 738.392 / 315.353 | 421.000 / 816.000 / 395.000 | 423.031 / 738.375 / 315.344 | -0.008 / -0.017 / -0.010 |
| 3 | 12 | Right | 422.796 / 738.927 / 316.131 | 422.796 / 738.927 / 316.131 | 421.000 / 816.000 / 395.000 | 422.781 / 738.906 / 316.125 | -0.015 / -0.021 / -0.006 |
| 3 | 13 | Right | 423.041 / 739.556 / 316.516 | 423.041 / 739.556 / 316.516 | 421.000 / 816.000 / 395.000 | 423.031 / 739.531 / 316.500 | -0.009 / -0.025 / -0.016 |
| 4 | 1 | Figure 4 caption | 77.929 / 394.412 / 316.483 | 77.929 / 394.412 / 316.483 | 76.000 / 411.781 / 335.781 | 77.922 / 394.391 / 316.469 | -0.007 / -0.021 / -0.015 |
| 4 | 2 | Left | 78.066 / 394.580 / 316.514 | 78.066 / 394.580 / 316.514 | 76.000 / 411.781 / 335.781 | 78.062 / 394.562 / 316.500 | -0.004 / -0.017 / -0.014 |
| 4 | 3 | Left | 78.234 / 251.034 / 172.800 | 78.234 / 251.034 / 172.800 | 76.000 / 253.000 / 177.000 | 78.219 / 251.016 / 172.797 | -0.015 / -0.018 / -0.003 |
| 4 | 4 | Left | 77.725 / 394.558 / 316.833 | 77.725 / 394.558 / 316.833 | 76.000 / 411.781 / 335.781 | 77.719 / 394.547 / 316.828 | -0.006 / -0.011 / -0.005 |
| 4 | 5 | Left | 78.173 / 394.386 / 316.213 | 78.173 / 394.386 / 316.213 | 76.000 / 411.781 / 335.781 | 78.172 / 394.375 / 316.203 | -0.001 / -0.011 / -0.010 |
| 4 | 6 | Left | 77.806 / 393.915 / 316.110 | 77.806 / 393.915 / 316.110 | 76.000 / 411.781 / 335.781 | 77.797 / 393.906 / 316.109 | -0.009 / -0.009 / 0.000 |
| 4 | 7 | Left | 78.120 / 392.801 / 314.681 | 78.120 / 392.801 / 314.681 | 76.000 / 411.781 / 335.781 | 78.109 / 392.781 / 314.672 | -0.010 / -0.020 / -0.009 |
| 4 | 8 | Left | 78.213 / 393.201 / 314.989 | 78.213 / 393.201 / 314.989 | 76.000 / 411.781 / 335.781 | 78.203 / 393.188 / 314.984 | -0.009 / -0.014 / -0.004 |
| 4 | 9 | Left | 78.184 / 394.560 / 316.376 | 78.184 / 394.560 / 316.376 | 76.000 / 411.781 / 335.781 | 78.172 / 394.547 / 316.375 | -0.013 / -0.013 / -0.001 |
| 4 | 10 | Right | 423.039 / 737.615 / 314.576 | 423.039 / 737.615 / 314.576 | 421.000 / 816.000 / 395.000 | 423.031 / 737.594 / 314.562 | -0.008 / -0.021 / -0.013 |
| 4 | 11 | Right | 422.965 / 739.575 / 316.610 | 422.965 / 739.575 / 316.610 | 421.000 / 816.000 / 395.000 | 422.953 / 739.562 / 316.609 | -0.012 / -0.012 / 0.000 |
| 4 | 12 | Right | 423.066 / 738.257 / 315.190 | 423.066 / 738.257 / 315.190 | 421.000 / 816.000 / 395.000 | 423.062 / 738.250 / 315.188 | -0.004 / -0.007 / -0.003 |
| 4 | 13 | Right | 422.981 / 737.714 / 314.733 | 422.981 / 737.714 / 314.733 | 421.000 / 816.000 / 395.000 | 422.969 / 737.688 / 314.719 | -0.013 / -0.027 / -0.014 |
| 4 | 14 | Right | 423.234 / 673.813 / 250.579 | 423.234 / 673.813 / 250.579 | 421.000 / 676.000 / 255.000 | 423.219 / 673.797 / 250.578 | -0.015 / -0.016 / -0.001 |
| 4 | 15 | Right | 423.068 / 738.942 / 315.874 | 423.068 / 738.942 / 315.874 | 421.000 / 816.000 / 395.000 | 423.062 / 738.922 / 315.859 | -0.005 / -0.020 / -0.015 |

## Full-text Chrome stress test

The `copy` array matched `980ee16d` byte for byte. The focused `fits dense Chinese` test passed. A separate run of the same fixture recorded both modes at each zoom. In-place and dual modes returned identical sizes and ratios. Each of the 12 page measurements had zero bottom and right overflow, scroll excess, neighbor overlap, protected-area overlap and tail failures. The maximum box error was 0.02424 px. The lowest body font as a percentage of the page cap was 82.77%, above the 65% minimum. All page ratios were below 1.55.

| Zoom in both modes | Figure 3 font px | Page 3 min px | Page 3 max/min | Page 4 min px | Page 4 max/min |
|---:|---:|---:|---:|---:|---:|
| 53% | 5.75227 | 5.24965 | 1.2075 | 5.68883 | 1.1143 |
| 92% | 9.98507 | 9.10723 | 1.2082 | 9.82659 | 1.1197 |
| 132% | 14.32640 | 13.08230 | 1.2068 | 14.39190 | 1.0970 |

### Four page orientations

The automated test in `tests/translate-browser.test.mjs` runs both modes at 53%, 92% and 132% with 0°, 90°, 180° and 270° page rotation. The 5,957-byte `copy` declaration has SHA-256 `767c9e916cc2793ccb1606c8c8249d4c8c0ab35645e9d314adb355194f0927cd`. Each combination uses the same 21 stress translations, with rounded line coordinates on pages 3 and 4, plus three synthetic single-column blocks. Those blocks reuse page 3 translations 3, 9 and 7, with left and right margins and `columnInterval=[0,1]`. The other intervals are `[0,0.5008]` and `[0.5008,1]`.

An independent Chrome run used production `layout`, `visible`, `PageTranslation`, the bundled CSS and KaTeX fonts with white canvas tiles and a fixture queue. It inverted visual rectangles into reading coordinates before checking the original ink, formula boxes, visible text ranges, masks and guards. These are synthetic rotations. The separate PDFium tests passed 64 chart, table and separator raster comparisons across four rotations and both modes. Eight further comparisons cover gutter review numbers at 0°. The worker adds page rotation to intrinsic glyph orientation in `extract.rs`. The corresponding ink and limits rotate, while `layout.rs` computes column intervals in reading order. Only horizontal text that turns with the page enters the rotated flow. Independently oriented text and grouped spanning labels retain per-line placement.

| Measurement across 24 combinations | b8a7be61 | After correction |
|---|---:|---:|
| Observations missing text / omitted characters | 24 / 114 | 0 / 0 |
| Max body size relative to cap | 107.71% | 100% |
| Max text range excursion beyond button | 86 px | 0.015625 px |
| Max formula excursion | 18.672 px | 0 px |
| Max adjacent mask overlap | 2 px | 0 px |
| Max mask overlap with neighboring text | 1.992 px | 0 px |
| Max excess beyond lower guard | 1.303 px | 0 px |
| Page 4 block 6 at 132%, 180°, right overhang beyond source ink | 88.460 px | 0 px |

Each angle contributed 144 complete paragraphs, 984 visible text-range fragments and 72 inline formulas after correction. The largest absolute left, right or width error for the flow or its child was 0.0279 px, including a 0.0263 px maximum on the synthetic single-column page. No mask holes, lane crossings, scroll excess, tail losses, neighboring paragraph overlaps or protected-area intrusions were detected. The maximum range excursion is within the unchanged 0.25 px tolerance. The test also checks that formulas stay on one line, justified non-final prose lines end within 1 px of the box edge and final lines start within 1 px of the ink left. No dialog content contributes to the text comparison.

| Zoom, all modes and angles | Lowest body size / cap | Highest page max/min | Max box error (px) |
|---:|---:|---:|---:|
| 53% | 82.82% | 1.2075 | 0.0278 |
| 92% | 82.77% | 1.2082 | 0.0263 |
| 132% | 82.87% | 1.2068 | 0.0279 |

## Native macOS WKWebView

A Swift AppKit harness loaded the Vite production-mode probe over loopback HTTP in a 1000 × 1200 borderless `WKWebView`. The post-fix Chrome probe and native WebKit loaded byte-identical JavaScript for the main run. The probe rendered `PageTranslation` with all five production stylesheets, including `reader.css`, `translate.css` and KaTeX CSS. It allowed natural line wrapping with no forced line breaks.

- macOS 27.3 (26C62), WebKit framework 22626.1.17.11.6, DPR 2, `document.fonts.status = loaded`
- UA `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`
- `Reader.tsx` SHA-256 `59618230ee32cedde0f36efa8f1757e58520ff9df26feb20a9800ae7af2e54d3`
- `PageTranslation.tsx` SHA-256 `930fdaada961f50f6711e8155cd7db8957da01ebea77071940cd116990052f3f`
- `translate.css` SHA-256 `dd42b26bd7653641af1d32dc90c609046eeed9089e696c709ef9572eee045e8d`
- Bundled probe CSS SHA-256 `fc7a2eae229e2bdb5b86b6cb92079b14559fe5cb98c275569f5aa4ba7108bb51`

The main run used real KaTeX. A second run made the KaTeX dependency throw for `E=mc^2` alone to exercise the component’s `.page-math` catch path. Both runs used identical CSS. The other three prose cases and all 13 Atlas page 3 blocks returned identical measurements in both runs.

### Inputs for the four prose cases

Each block used `turn=0`, `heading=false`, `columnId=0` and `columnInterval=[0,1]`. For successive top coordinates `t = 0.08, 0.24, 0.40, 0.56`, the two normalized source lines were `[0.1,t,0.9,t+0.025]` and `[0.1,t+0.03,0.82,t+0.055]`. The four translations in order were

```text
这是纯中文段落，用于验证非末行右缘和末行左齐。这里继续加入更多汉字内容，确保第一行被充分排版并且末行保留左对齐，同时再追加一段中文字符用于覆盖多行换行测量，再增加更长的中文句子来确保第三行末尾明显短于原文墨迹右缘，从而直接检查末行左齐。
中英混排 mixed English words 用于验证 justified text。这里加入 additional English words and 中文字符，让首行与末行形成可测量的不同宽度。
公式保持 nowrap $x^2+y^2=z^2$ 并继续排版，同时加入更多文字验证非末行右缘。公式后继续追加中文内容，确保末行左齐。
页面数学回退 $E=mc^2$ 保持完整并与周围中文一起排版，段落自然换行后继续检查行内公式的间距和末行左对齐。
```

### Text ranges

The four synthetic prose cases used original ink from 81.600 to 734.400 px. Their rendered bounds were 81.594 to 734.391 px. The captions used the actual page 3 line coordinates and complete stress translations. All six cases computed `text-align: justify` and `text-align-last: left` in `system-ui, sans-serif`. The table groups non-formula text ranges by line, in **left, top, right, bottom** order relative to the page. Formula ranges were checked separately. All 11 non-final lines ended at the right edge of their text boxes. Each of the six final lines started at the left edge.

| Case | Font / line height px | Client and scroll W × H | Range rectangles in reading order |
|---|---:|---:|---|
| Chinese without spaces | 14.779 / 19.508 | 653 × 58 | (81.59, 85.51, 734.39, 102.91)<br>(81.59, 104.99, 734.39, 122.40)<br>(81.59, 124.48, 521.52, 141.88) |
| Chinese and English | 20.180 / 26.638 | 653 × 58 | (81.59, 254.87, 734.39, 278.63)<br>(81.59, 281.49, 686.31, 305.26) |
| Inline KaTeX | 21.605 / 28.518 | 653 × 58 | (81.59, 423.92, 734.39, 449.36)<br>(81.59, 453.90, 593.04, 479.34) |
| page-math fallback | 22.165 / 29.258 | 653 × 58 | (81.59, 592.92, 734.39, 619.03)<br>(81.59, 622.16, 540.28, 648.26) |
| Figure 2 | 10.760 / 13.450 | 315 × 42 | (78.14, 267.20, 393.00, 279.87)<br>(78.14, 280.63, 393.00, 293.30)<br>(78.14, 294.07, 185.68, 306.74) |
| Figure 3 | 10.855 / 13.569 | 315 × 71 | (423.14, 401.32, 737.89, 414.10)<br>(423.14, 414.87, 737.89, 427.65)<br>(423.14, 428.41, 737.89, 441.20)<br>(423.14, 441.96, 737.89, 454.74)<br>(423.14, 456.62, 498.68, 469.40) |

### Formula bounds and overflow

Every listed formula element computed `white-space: nowrap` and `text-align: left` and produced one client rectangle. Each KaTeX expression has an accessible wrapper and a nested root. The fallback has one element. The probe checked all text-node ranges, including formula descendants, and the formula containers against the text box. Maximum excursion and horizontal and vertical scroll excess were all zero in both WebKit runs.

| Case | Element | Rectangle (left, top, right, bottom) |
|---|---|---|
| Inline KaTeX | KaTeX 1 wrapper | (247.76, 423.92, 363.67, 449.36) |
| Inline KaTeX | KaTeX 1 root | (247.76, 425.30, 363.67, 450.68) |
| page-math fallback | page-math | (221.74, 592.92, 303.42, 619.03) |
| Figure 3 | KaTeX 1 wrapper | (588.46, 441.96, 593.13, 454.74) |
| Figure 3 | KaTeX 1 root | (588.46, 442.65, 593.13, 455.41) |
| Figure 3 | KaTeX 2 wrapper | (677.71, 441.96, 682.38, 454.74) |
| Figure 3 | KaTeX 2 root | (677.71, 442.65, 682.38, 455.41) |
