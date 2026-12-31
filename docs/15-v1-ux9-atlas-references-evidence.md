# v1.0-UX-9 Atlas references evidence

This report records a read-only diagnostic of Atlas `2612.12474v1` using the current worker build. The source is identified by SHA-256 `453c9179c1fc677dc9ea9362816830e16a3cbb9ee3715fced5396a1ebe8d4bfe` and was never modified. The report uses Atlas identifiers, page numbers, and block ordinals only.

## Index and reference span

- PDF pages: **73**
- Academic index blocks: **1423**
- Parsed citation references: **285**
- Citation mentions: **140**
- Direct PDF citation links: **139**
- Reference blocks retained in the index: **570**
- Reference span: PDF pages **10–20** inclusive. Page 10 contains the `References` heading.
- Reference translation blocks: **0**
- Reference LLM or translation batches: **0**
- Reference overlay or mask candidates: **0**
- Body blocks after References: **690**. The current worker run produced 853 translation blocks overall. The first resumed page is page 21, the Contents page, with 11 translation blocks. The first appendix prose page is page 22, `A. Atlas`, with 14 translation blocks.

The per-page reference rows below use zero-based block ordinals within each page and column IDs emitted by the worker.

| PDF page | Indexed raw blocks | Translatable blocks | Reference block ranges |
| --- | ---: | ---: | --- |
| 10 | 59 | 0 | c0 0–24 c1 25–58 |
| 11 | 61 | 0 | c0 0–32 c1 33–60 |
| 12 | 38 | 0 | c0 0–20 c1 21–37 |
| 13 | 52 | 0 | c0 0–21 c1 22–51 |
| 14 | 53 | 0 | c0 0–24 c1 25–52 |
| 15 | 58 | 0 | c0 0–30 c1 31–57 |
| 16 | 58 | 0 | c0 0–27 c1 28–57 |
| 17 | 63 | 0 | c0 0–30 c1 31–62 |
| 18 | 58 | 0 | c0 0–30 c1 31–57 |
| 19 | 46 | 0 | c0 0–20 c1 21–45 |
| 20 | 24 | 0 | c0 0–23 |

## Appendix recovery

| Heading | Start page | End page before next heading | Body blocks in span |
| --- | ---: | ---: | ---: |
| A. Atlas | 22 | 29 | 120 |
| B. Training | 30 | 33 | 51 |
| C. Training efficiency | 34 | 34 | 8 |
| D. Extended related work | 35 | 36 | 18 |
| E. Reconstruction | 37 | 41 | 82 |
| F. Generation | 42 | 43 | 13 |
| G. View synthesis as pretraining for 3D | 44 | 53 | 141 |
| H. Ablations | 54 | 57 | 119 |
| I. Reconstruction-Generation Spectrum | 58 | 64 | 36 |
| J. Space-time control | 65 | 71 | 49 |
| K. Scaling with pretraining | 72 | 73 | 40 |

The appendix headings detected in the resumed region are `A. Atlas` on page 22, `B. Training` on page 30, `C. Training efficiency` on page 34, `D. Extended related work` on page 35, `E. Reconstruction` on page 37, `F. Generation` on page 42, `G. View synthesis as pretraining for 3D` on page 44, `H. Ablations` on page 54, `I. Reconstruction-Generation Spectrum` on page 58, `J. Space-time control` on page 65, and `K. Scaling with pretraining` on page 72. Their resumed body blocks are non-zero.

## Existing Atlas geometry checks

| PDF page | Raw translation blocks | Filtered translation blocks |
| --- | ---: | ---: |
| 1 | 13 | 13 |
| 2 | 16 | 16 |
| 3 | 13 | 13 |
| 4 | 15 | 15 |

Page 3 retains **13** normal translation blocks and keeps section `3.1. Autoregressive diffusion` independent. The `eq:factorization` display equation has **0** translation blocks and **0** overlay or mask coverage. Figure 3's caption remains a normal body block and remains eligible for translation. The first four page counts are **13/16/13/15**, matching the existing Atlas baseline.

The sample contains a Conclusion heading on page 9 with 10 normal translation blocks. It contains no Acknowledgements or Broader Impact heading, so those two requested section checks are not applicable to this exact Atlas sample. Generic heading handling remains covered by the academic parser unit tests.

## Pending-order and cache safety

The production worker now returns `BUSY` from `translation_blocks` whenever Tier-1 academic indexing is still pending. This check executes before paragraph planning, PaperLibrary cache lookup, cache replay or write, and before any gateway batch can be formed. The added Rust unit test `translation_waits_for_academic_index_before_any_plan` asserts pending=`BUSY` and complete-index=`Ok(())`.

A complete text cache without a valid academic index is now treated as non-reusable for bounded documents. The worker reopens the immutable PDF and rebuilds the structure index, preventing old reference translations from being replayed while preserving normal cache reuse after a valid academic index is available. Very large documents that intentionally skip Tier-1 indexing may retain their text cache, but translation remains `BUSY` because eligibility is still unknown. Existing cache-hit/miss and translation HTTP-count tests continue to cover normal cache behavior.

## Citation portal

The academic index retained all **285** reference entries and **140** citation mentions, including **139** direct PDF goto links. Reference text remains in `PageText` and the index. Skipping applies only to translation planning, so full-text search, selection/copy, hover previews, and reference navigation keep their source text and targets.

## Evidence handling

The diagnostic used a temporary cache and a freshly rebuilt worker. The source PDF, real papers database, and tracked fixture PDFs were read-only. No user absolute path is included in this report.
