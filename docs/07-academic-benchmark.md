# Academic structure acceptance benchmark

This benchmark records the independent acceptance evidence for Issue #14. The
rules are taken from `docs/02-academic-parsing-and-agent-strategy.md` §1.6 and
§8 and `docs/04-contracts-and-quality-gates.md` §4 and §8.2. The documented
targets are citation F1 ≥ 0.99 for internal links and ≥ 0.92 for no-link
citations, figure/table/equation localization and caption recall ≥ 0.95, and a
typical 15-page background parse below 200 ms with a warm cache reopen below 10
ms. The documents do not define a separate Issue #14 numeric threshold beyond
those design targets, so any smaller label subset is reported as a sampled
recall with its denominator and is not presented as whole-paper accuracy.

## Samples and selection

The sample set consists of the four existing public papers plus `arXiv:1006.1024`
for a genuine PDF with zero `/Link` annotations. The four original papers are
the Transformer, AlexNet, ResNet, and Bahdanau et al. papers. Selection was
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

The genuine PDFium run covered five papers, 56 pages, and two cold/warm runs per
paper. Cold tier-1 parse times were 47.854 ms for Transformer, 16.949 ms for
AlexNet, 34.678 ms for ResNet, 26.193 ms for Bahdanau, and 132.255 ms for
arXiv:1006.1024. Every cold run was below the documented 200 ms typical-paper
budget, including the no-link sample. Warm tier-1 work was reported as 0 µs on
all five cache hits, with warm open times from 0.851 ms to 1.303 ms, below the
10 ms warm reopen target.

The run verified the original PDF hashes before and after parsing. No PDF was
added to the repository. The four existing samples yielded 22, 25, 31, and 4
validated sections respectively. The no-link IEEE-style sample yielded 19
sections after the Roman-numeral fallback fix. The fallback still intentionally
reports a few publisher-specific appendix and table-heading candidates, so the
section numbers are evidence counts rather than a claim that every heading in
those papers is perfect.

The independent sampled labels and the measured numerators/denominators are
stored in the manifest. The sampled evidence must be read together with the
limitations field. It does not claim that a small hand-reviewed subset proves
the full-paper accuracy gate.

The scored subset from the final parser run was 13/14 section title-page cases
(92.86% sampled recall), 8/8 figure/table/equation cases (100% sampled recall,
IoU ≥ 0.50 and confidence ≥ 0.75), and 2/2 independently reviewed no-link
numeric markers in the AlexNet page-0 case. The 1409.0473 Author-Year labels
remain a diagnostic case because PDFium's extracted body-line page assignment
does not agree with the visible page assignment for one marker. Its explicit
year-only markers were left unconfirmed, as required by the no-guess rule.
These denominators are the fixed reviewed cases, not parser success counts.

## UI and persistence evidence

`tests/academic-browser.test.mjs` builds the academic panel and runs it in
offline headless Chrome. It exercises the default AI mode, the directory and
figure/formula modes, page targets, exact normalized rectangles, and disabled
navigation for a confidence-0.60 entity. The existing translation browser
suite continues to cover the resizer, narrow layouts, tabs, dual translation,
selection translation, and Agent backlink behavior. The browser fixture uses a
mock IPC outline and explicitly does not claim native PDF rendering coverage.

Rust IPC tests cover document identity, entity rectangle bounds, malformed
responses, and cross-document rejection. Existing worker tests cover SQLite
reopen and cache behavior. A future acceptance run should add a deliberately
corrupted academic blob and old parser-version row to the worker fixture and
record those recovery timings explicitly.

## Limits and ignored work

No network service, model, LLM token, or thousand-page desktop window is used.
The benchmark does not include a full 200-page or 20-run performance protocol,
and it does not include all visible captions on every page. The constructed
link-disabled Author-Year replay is reported separately from genuine PDF
accuracy. The no-link sample's section fallback limitation is recorded above.
