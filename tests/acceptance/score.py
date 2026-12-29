"""Compare measurements with typesetting coordinates, never with prior engine dumps."""
from collections import Counter
import json


def box(row, page, rect):
    x0, y0, x1, y1 = rect
    if page == 1:
        left, top, right, bottom = (x0-30)/540, (756-y1)/720, (x1-30)/540, (756-y0)/720
    else:
        left, top, right, bottom = x0/600, 1-y1/792, x1/600, 1-y0/792
    for _ in range(row["rotation"][page]//90):
        left, top, right, bottom = 1-bottom, left, 1-top, right
    return [left, top, right, bottom]


def iou(expected, actual):
    def area(r):
        return max(0, r[2]-r[0])*max(0, r[3]-r[1])
    overlap = area([op(a, b) for a, b, op in zip(expected, actual, [max, max, min, min])])
    return overlap/(area(actual)+area(expected)-overlap)


def structures(row, got, sums, errors):
    headings = ["1 Introduction", "2 Methods", "3 Results"]
    source = "pdf-outlines" if row["outlined"] else "deterministic-layout"
    for page, title in enumerate(headings):
        assert sum((s["title"], s["startPage"], s["source"]) == (title, page, source)
                   for s in got["sections"]) == 1, (row["id"], title)
        sums["toc"] += 1
    ref, = got["references"]
    mention, = got["mentions"]
    method = "pdf-link-goto" if row["linked"] else "numeric-rule"
    assert ref["label"] == "1" and ref["pageIndex"] == 3 and row["field"] in ref["text"]
    assert ref["authors"] == ["stone"] and ref["year"] == 2015, ref
    assert ref["mentions"] == [mention["id"]] and mention["referenceIds"] == [ref["id"]]
    assert mention["confirmed"] and mention["confidence"] >= .75
    assert (mention["pageIndex"], mention["text"], mention["method"]) == (0, "[1]", method)
    sums[method] += 1

    labels = [("figure", 0, "1", "Observations.", [60, 156, 280, 276])]
    if row["layout"] == "table":
        for p, caption in enumerate(["Counts.", "Continued."], 1):
            labels.append(("table", p, "1", caption, [60, 96, 280, 181]))
    for k in range(14 if row["layout"] == "math" else 1):
        y = 610-23*k
        # Courier at 16pt advances 9.6pt. Include the separated number.
        labels.append(("equation", 2, str(k+1), f"({k+1})", [84, y-4, 324 if k < 9 else 334, y+12]))
    entities = got["entities"]
    assert len(entities) == len({e["id"] for e in entities}) == len(labels), row["id"]
    for kind, page, number, caption, rect in labels:
        entity, = [e for e in entities if (e["kind"], e["pageIndex"], e["number"]) == (kind, page, number)]
        expected = box(row, page, rect)
        hit = iou(expected, entity["bbox"])
        assert hit >= .50 and entity["confidence"] >= .75, (row["id"], entity, expected)
        assert caption in entity["caption"], (row["id"], entity)
        errors.append(1-hit)
        sums[kind] += 1


def score(root, samples):
    sums, errors = Counter(), []
    for row in samples:
        i = row["id"]
        got = json.loads((root / f"{i}.json").read_text())
        print("score", i, row["field"], got["metadata"], got.get("kind", "LIMIT"), flush=True)
        assert got["rotation"] == row["rotation"]
        if row["downgrade"]:
            assert got["kind"] == row["downgrade"] and got["text"] == [""]
            assert got["metadata"] == [None]*3 and not got["mentions"] and not got["entities"]
            sums["abstained"] += 1
            continue
        for field, actual in zip(["author", "venue", "year"], got["metadata"], strict=True):
            sums[field + "_present"] += actual is not None
            assert str(actual) == row[field], (i, field, actual, row[field])
            sums[field + "_correct"] += 1
        lines = [row["title"], row["claim"]]
        if row["layout"] == "double":
            lines += [f"Sample {k} recorded {i*k+3} events." for k in range(10)]
            lines += [f"Control {k} retained {100-k*i} observations." for k in range(10)]
            assert "mesure du débit. Prueba de precisión." in got["text"][1]
            sums["multilingual"] += 1
            if row["extra_script"]:
                assert got["text"][1].splitlines()[-3:] == ["中文", "fi", "e\u0301"]
                sums["unicode"] += 1
        lines.append(row["result"])
        text = got["text"][0].splitlines()
        positions = [text.index(line) for line in lines]
        assert positions == sorted(set(positions)), (i, positions)
        sums["lines"] += len(lines)
        sums["order"] += 1
        if row["layout"] == "review":
            assert got["text"][1].splitlines()[-18:] == [f"Measured response in group {k}." for k in range(18)]
            sums["review"] += 18
        if row["pages"] > 100:
            assert got["limit"] is True
            sums["limited"] += 1
            continue
        assert got["space"] == "visual-normalized-v1"
        structures(row, got, sums, errors)
        if i <= 10:
            text, image = got["targets"]["anchors"]
            for anchor in (text, image):
                assert anchor["docId"] == "sha256:"+row["sha256"]
                assert anchor["geometryVersion"] == "visual-normalized-v1" and anchor["pageIndex"] == 1
            # Six Courier characters. Ink lies inside the 72pt advance box.
            assert iou(box(row, 1, [90, 635, 162, 650]), text["bbox"]) >= .75
            expected = box(row, 1, [105, 465, 225, 555])
            assert max(abs(a-b) for a, b in zip(expected, image["bbox"])) <= 1e-9
            sums["anchors"] += 2
    assert sums == Counter(order=21, lines=223, toc=57, figure=19, table=4, equation=45,
                           **{"pdf-link-goto": 9, "numeric-rule": 10}, review=36, multilingual=8, unicode=7,
                           limited=2, abstained=3, anchors=20,
                           author_present=21, venue_present=21, year_present=21,
                           author_correct=21, venue_correct=21, year_correct=21), sums
    result = dict(sums, min_iou=1-max(errors))
    print(json.dumps(result, sort_keys=True), flush=True)
    (root / "score.json").write_text(json.dumps(result, indent=2))
