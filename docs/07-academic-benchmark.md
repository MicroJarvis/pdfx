# Academic structure acceptance benchmark

This benchmark records the independent acceptance evidence for Issue #14. The
direct design gates are `docs/02-academic-parsing-and-agent-strategy.md` §1.4
for citation binding, §1.6 for the `/Outlines`-first and layout-fallback TOC,
§8 for the proposed benchmark targets, and `docs/04-contracts-and-quality-gates.md`
§4 and §8.2 for the IPC and release measurements. The documented targets are
citation F1 ≥ 0.99 for internal links and ≥ 0.92 for no-link citations,
figure/table/equation localization and caption recall ≥ 0.95, and a typical
15-page Tier-1 background parse below 200 ms with a warm cache reopen below 10
ms. The documents do not define a separate Issue #14 numeric threshold beyond
those design targets, so any smaller label subset is reported as sampled recall
with its denominator and is not presented as whole-paper accuracy.

`docs/04` §8.1 and §8.2 also specify a 200-page file with 20 cold application
starts, 20 warm previews, 20 cross-page returns, and 20 cached screenshots.
That is an M1–M3 whole-application release protocol, with UI presentation and
memory timing points. It is outside the Issue #14 academic Tier-1 backend
budget. The private sample directory used here contains no 200-page file, so
that application protocol is not claimed as run. The backend evidence below
does include 20 offline cold and 20 warm PDFium index runs per available paper.

## Samples and selection

The sample set consists of the four existing public papers plus `arXiv:1006.1024`
for Roman-numeral headings and additional internal-link entities. The four
original papers are the Transformer, AlexNet, ResNet, and Bahdanau et al.
papers. AlexNet is the genuine public sample with zero `/Link` annotations.
Selection was
fixed before reading parser output. Each selected page was reviewed from the
visible PDF page or its independently rendered page image. Captions, section
titles, marker text, page indexes, and approximate normalized rectangles were
entered by hand in `07-academic-labels.json`. The JSON contains no parser
output, generated entity IDs, or copied PDF bytes.

The labels intentionally cover isolated cases that can be checked without a
full copyrighted document. The entity labels cover a page with one visible
figure or table, and the citation labels cover numeric, internal-link, and
Author-Year markers. The Author-Year fallback case is a link-disabled replay
of the independently labeled Bahdanau pages. It is marked `constructed` in the
manifest and is excluded from the genuine-PDF sample denominator.

## Reproduction

1. Obtain the five public PDFs from the `source` fields in the manifest and
   place them in a private directory. Do not commit them.
2. Verify each file against the `sha256` field.
3. Run the real PDFium sample test.

```sh
PDFX_PAPERS=/private/pdfx-papers \
  cargo test -p pdfx-pdf-worker --test index academic_papers \
  --release --locked -- --ignored --nocapture
```

The test runs each paper cold and reopens it warm. It prints the SHA, page
count, tier timings, section/entity/reference/mention counts, and direct-link
count. It also verifies that the original bytes have the same hash after both
runs. The timing output is evidence for the parser budget and is kept separate
from accuracy labels.

## Scoring method

For citations, a true positive requires the visible marker page and text to
match a manifest label and the resolved reference to match the independently
reviewed author/year or numeric label. A marker with no safe reference is an
unconfirmed case and counts as neither a true positive nor an allowed jump.
Precision, recall, and F1 are computed from TP, FP, and FN. A value of exactly
0.75 is confirmed and 0.74999 is unconfirmed, as covered by the Rust boundary
test.

For entities, the kind, number, zero-based page, caption text, and rectangle
are checked. A rectangle is correct when its intersection-over-union with the
independent label is at least 0.50 and the caption rectangle contains the
reviewed caption line. The report lists sampled entity recall and the number
of low-confidence or duplicate predictions separately.

For sections, the normalized title and zero-based page must match. A valid
`/Outlines` node is preferred only when at least three outline nodes resolve to
visible heading lines. Otherwise the deterministic layout fallback is used.

## Evidence run on 2026-12-28

The genuine PDFium run covered five papers and 56 pages. In a 20-run offline
cold sample per paper, Tier-1 parse P50/P95/max times were Transformer
44.855/50.131/58.743 ms, AlexNet 17.224/19.230/20.541 ms, ResNet
35.911/40.945/41.375 ms, Bahdanau 27.307/32.696/33.485 ms, and
arXiv:1006.1024 134.014/151.217/183.199 ms. All 100 cold runs were below the
documented 200 ms typical-paper budget. A separate 20-run warm sample reported
Tier-1 work as 0 µs on every cache hit, with warm-open P50/P95/max of
Transformer 4.966/7.764/10.110 ms, AlexNet 1.614/4.202/37.964 ms, ResNet
1.550/1.756/7.402 ms, Bahdanau 1.285/1.571/3.579 ms, and arXiv:1006.1024
1.580/1.818/2.078 ms. The warm target is met by P95 for every sample. The
AlexNet maximum is an isolated timing outlier and does not change the P95.

The run verified the original PDF hashes before and after parsing. No PDF was
added to the repository. The four existing samples yielded 22, 25, 31, and 18
validated sections respectively. The Roman-numeral IEEE-style sample yielded 19
sections after the Roman-numeral fallback fix. The fallback still intentionally
reports a few publisher-specific appendix and table-heading candidates, so the
section numbers are evidence counts rather than a claim that every heading in
those papers is perfect.

The independent sampled labels and the measured numerators/denominators are
stored in the manifest. The sampled evidence must be read together with the
limitations field. It does not claim that a small hand-reviewed subset proves
the full-paper accuracy gate.

The scored subset from the final parser run was 14/14 section title-page cases
(100% sampled recall after correcting one independent transcription), 8/8
figure/table/equation cases (100% sampled recall, IoU ≥ 0.50 and confidence ≥
0.75), 6/6 internal-GoTo citation labels, and 2/2 independently reviewed
no-link numeric markers in the AlexNet page-0 case. The internal-GoTo labels
are Transformer 1/1, ResNet 1/1, Bahdanau 3/3, and 1006.1024 1/1. The
independent no-link AlexNet markers `[16]` and `[4]` resolved to `ref_16` and
`ref_4` at confidence 0.86 with reverse mentions present. The 1006.1024 GoTo
marker `[1]` resolved to the Gallager entry (`ref_1_2`) at confidence 0.99.
The corrected section case is `1006.1024`, printed page 1 and
zero-based `PageIndex=0`: the visible top-level heading is `II. NONBINARY
LDPC-CODED MODULATIONS`, while `A. System Model` is its child. The previous
hand label `II. SYSTEM MODEL` was wrong, and the denominator remains 14.

The reported Bahdanau mismatch was an implementation defect, not a page-label
offset. On the independently rendered printed page 1 (`PageIndex=0`), the
visible marker is `Kalchbrenner and Blunsom (2013)`. PDFium's body line and
marker bbox were also on `PageIndex=0`, and the two `/Link` rectangles covered
the author text and year. The GoTo target resolves to the independently parsed
`Kalchbrenner ... (2013)` reference on `PageIndex=10`, printed page 11. The
old result exposed only `(2013)` with no reference and confidence 0.55 because
the fallback selected `blunsom` as the author and refused a direct target when
the heuristic key disagreed. The fix uses the leading surname for narrative
`and` forms and allows a unique resolved GoTo target to take precedence. The
same marker is now confirmed at confidence 0.99 with reverse mention
`ref_ay16.mentions` containing it.

The link-disabled replay of the same PDF had no `/Link` annotations and
confirmed the three independent page-0 narrative markers `(2013)`, `(2014)`,
and `(2014b)` at confidence 0.86. The duplicate `Graves (2013)` case on
`PageIndex=7` remained 0.55 and unconfirmed because two References entries
share the author and year. This demonstrates the 0.75 gate on both sides. The
denominators are fixed reviewed cases and controlled replay cases, never parser
success counts.

## UI and persistence evidence

`tests/academic-browser.test.mjs` builds the academic panel and runs it in
offline headless Chrome. It exercises the default AI mode, the directory and
figure/formula modes, page targets, exact normalized rectangles, and disabled
navigation for a confidence-0.60 entity. The existing translation browser
suite continues to cover the resizer, narrow layouts, tabs, dual translation,
selection translation, and Agent backlink behavior. The browser fixture uses a
mock IPC outline and explicitly does not claim native PDF rendering coverage.

Rust IPC tests cover document identity, entity rectangle bounds, malformed
responses, and cross-document rejection. `academic_cache_corruption_rebuilds_without_writing_pdf`
was run against the private Bahdanau PDF with an isolated temporary SQLite
directory. It first wrote a complete academic index, changed only that copy's
`academic_index.body` to a three-byte blob, reopened the same document, and
observed `cached=false`, a rebuilt index, and Tier-1 24.916 ms. The original
PDF SHA-256 was unchanged. The browser fixture remains a mock IPC test and
does not claim native PDF rendering coverage.

## Limits and ignored work

No network service, model, LLM token, or thousand-page desktop window is used.
The full docs/04 200-page whole-application protocol was not run because no
200-page local fixture or desktop presentation harness was available. The
backend 20-run cold/warm protocol reported above is offline PDFium timing only,
and does not substitute for that UI protocol. The benchmark does not include
all visible captions on every page. The link-disabled Author-Year replay is a
controlled derivative PDF and is reported separately from genuine PDF
accuracy. The Roman-numeral sample still produces publisher-specific appendix and
table-heading candidates, so section totals remain sampled evidence rather than
proof of whole-paper TOC perfection.
