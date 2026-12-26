"""Read-only replay of a fixed reader-long plan. No GUI or PDF access."""
from collections import Counter, defaultdict
import csv
import json
import math
from pathlib import Path
import sys


def number(x):
    return type(x) in (int, float) and math.isfinite(x)


def failures(raw, zoom, cycle, target, mode):
    # Keep the source object intact. Do not coerce missing values or JSON null.
    inset = raw.get("inset")
    color = "0,0,255,255" if target == 9999 else "255,0,0,255"
    changes = raw.get("changes")
    timing = changes == []
    if mode == "hide":
        timing = (isinstance(changes, list) and len(changes) == 2
                  and all(isinstance(c, list) and len(c) == 2 and number(c[1]) for c in changes)
                  and [c[0] for c in changes] == ["hidden", "visible"]
                  and abs(changes[0][1] - 33) <= 15
                  and abs(changes[1][1] - changes[0][1] - 650) <= 50)
    checks = {
        "plan": (raw.get("mode"), raw.get("percent"), raw.get("cycle"), raw.get("target"))
                == (mode, zoom, cycle, target),
        "visibility": timing,
        "deadline": number(raw.get("elapsed")) and 0 <= raw["elapsed"] < 18000,
        "position": number(raw.get("initial")) and raw["initial"] == raw.get("top"),
        "inset": number(inset) and abs(inset - 20) <= (3 if zoom == 329 else 6),
        "page": raw.get("actual") == f"第 {target} 页" and raw.get("nav") == f"{target} / 10000",
        "color": raw.get("rgba") == raw.get("actualRgba") == color,
    }
    return [key for key, ok in checks.items() if not ok]


def decode(lines):
    events, landings, started, gaps = [], {}, set(), []
    end = None
    for line_no, line in enumerate(lines, 1):
        try:
            if line.startswith("WebView smoke: turn to "):
                started.add(len(landings) + 1)
            elif line.startswith("WebView smoke: landing "):
                raw = json.loads(line.split("landing ", 1)[1])
                landings[len(landings) + 1] = (line_no, raw)
            elif line.startswith("TRACE_END "):
                end = json.loads(line[10:])
            elif line.startswith("TRACE "):
                e = json.loads(line[6:])
                e["line"] = line_no
                d = e["data"]
                if e["source"] == "WK" and d["kind"] == "button":
                    started.add(d["turn"])
                events.append(e)
        except (ValueError, KeyError, TypeError):
            gaps.append(f"invalid line {line_no}")
    return events, landings, started, end, gaps


def align(events, end, turns, gaps):
    wk = [e["data"] for e in events if e["source"] == "WK"]
    if not end or end.get("count") != len(events) or end.get("lost") != 0:
        gaps.append("missing trailer or queue loss")
    for label, stream in [("native queue", events), ("WK", wk)]:
        if sorted(e["seq"] for e in stream) != list(range(len(stream))) or any(e["lost"] for e in stream):
            gaps.append(label + " sequence/loss")
    if not any(e["source"] == "NS" and e["data"]["kind"] == "installed" for e in events):
        gaps.append("monitor")
    clocks = defaultdict(list)
    starts = {}
    for d in wk:
        if d["kind"] == "button":
            starts[d["turn"]] = d["t"]
        if d["kind"] == "clock":
            clocks[d["anchor"]].append(d)
        if d["kind"].endswith("-error"):
            gaps.append(d["kind"])
    step = next((d["step"] for d in wk if d["kind"] == "resolution"), 0)
    if not number(step) or step <= 0:
        gaps.append("resolution")
    points = []
    for turn in range(turns + 1):
        if turn:
            local = [d for d in wk if d["turn"] == turn]
            kinds = Counter(d["kind"] for d in local)
            jumps = [d for d in local if d["kind"] == "call" and d["call"] == "jump"]
            if (kinds["button"] != 1 or kinds["sync"] != 1 or not kinds["scroll"]
                    or len(jumps) != 1):
                gaps.append(f"turn {turn} events")
        samples = [d for d in clocks[turn] if all(number(d.get(k)) for k in ("a", "b", "ms"))
                   and d["b"] >= d["a"]]
        if len(samples) != 5:
            gaps.append(f"clock {turn}")
            continue
        best = min(samples, key=lambda x: x["b"] - x["a"])
        mid = (best["a"] + best["b"]) / 2
        rtt = best["b"] - best["a"]
        points.append(dict(turn=turn, mid=mid, offset=best["ms"] - mid, rtt=rtt,
                           uncertainty_ms=rtt / 2 + step if number(step) and step > 0 else None))
    # Local midpoint estimates only. Events within the clock granularity may tie.
    for e in events:
        d = e["data"]
        if e["source"] == "WK":
            e["turn"] = d["turn"]
            e["wk_ms"] = d["t"]
        elif points:
            p = min(points, key=lambda p: abs(p["mid"] + p["offset"] - d["ms"]))
            e["wk_ms"] = d["ms"] - p["offset"]
        if e["turn"] in starts and "wk_ms" in e:
            e["relative_ms"] = e["wk_ms"] - starts[e["turn"]]
    offsets = [p["offset"] for p in points]
    return dict(step=step, points=points, trailer=end,
                drift_ms=max(offsets) - min(offsets) if len(points) > 1 else None)


def ledger(name, lines, rc, traced):
    events, landed, started, end, gaps = decode(lines)
    count = max([0, *started, *landed])
    if (lines and rc is None) or (rc is not None and rc < 0):
        gaps.append("process incomplete")
    legacy = any(line.startswith("WebView smoke: R4J ") for line in lines)
    calibration = align(events, end, count, gaps) if traced and not legacy and lines else None
    rows = []
    for i in range(1, 13):
        zoom, cycle, target = (329 if i <= 6 else 800), (i - 1) % 6 // 2 + 1, (9999 if i % 2 else 10000)
        row = dict(name=name, turn=i, zoom=zoom, cycle=cycle, target=target,
                   state="interrupted" if i in started else "not-started")
        if i in landed:
            line, raw = landed[i]
            failed = failures(raw, zoom, cycle, target, name.split("-")[-2])
            row.update(state="fail" if failed else "pass", failures=failed, line=line,
                       inset_present="inset" in raw, landing=raw)
        rows.append(row)
    if count and count not in landed:
        gaps.append("in-flight turn")
    coverage = "incomplete" if gaps else "window only"
    if not lines:
        coverage = "no records"
    elif legacy or not traced:
        coverage = "legacy, not calibrated here" if legacy else "unobserved"
    result = dict(name=name, rc=rc, gaps=gaps, calibration=calibration, coverage=coverage,
                  states=dict(Counter(r["state"] for r in rows)))
    if "-wheel-" in name:
        # The injected scroll must reach WK and persist, with the original
        # assertion still failing. A passing or unrelated failure is not proof.
        third = rows[2].get("landing", {})
        records = [e["data"] for e in events if e["turn"] == 3]
        result["positive"] = (
            coverage == "window only" and rc == 1 and count == 3
            and rows[0]["state"] == rows[1]["state"] == "pass"
            and [e.get("dy") for e in records if e["kind"] == "control-wheel"] == [212]
            and [e.get("dy") for e in records if e["kind"] == "wheel" and e.get("viewport")] == [-212]
            and [e.get("call") for e in records if e["kind"] == "call"] == ["jump"]
            and any(e.get("first") and e.get("top") == 15996215 for e in records)
            and third.get("initial") == 15996427 and third.get("top") == 15996215
            and third.get("actual") == "第 9998 页" and third.get("actualRgba") == "255,0,0,255"
            and rows[2]["state"] == "fail" and "deadline" in rows[2]["failures"]
            and "visibility" not in rows[2]["failures"] and "plan" not in rows[2]["failures"]
        )
    return rows, result, events


def replay(directory, plan, output):
    output.mkdir()
    runs = directory / "runs.jsonl"
    statuses = {}
    started = directory / "started.jsonl"
    launches = set()
    if started.exists():
        for line in started.read_text().splitlines():
            try:
                launches.add(json.loads(line)["name"])
            except ValueError:
                continue
    if runs.exists():
        for line in runs.read_text().splitlines():
            try:
                run = json.loads(line)
                statuses[run["name"]] = run["rc"]
            except ValueError:
                continue  # A truncated final status must not discard completed clicks.
    summaries = []
    with (output / "turns.csv").open("w", newline="") as file:
        writer = csv.DictWriter(file, "name turn zoom cycle target state failures line inset_present landing".split())
        writer.writeheader()
        for name in plan.read_text().splitlines():
            log = directory / (name + ".log")
            lines = log.read_text(errors="replace").splitlines() if log.exists() else []
            rows, summary, events = ledger(name, lines, statuses.get(name), "-raw-" not in name)
            summary["launched"] = bool(lines) or name in statuses or name in launches
            summaries.append(summary)
            for row in rows:
                if "landing" in row:
                    row["landing"] = json.dumps(row["landing"], ensure_ascii=False)
                writer.writerow(row)
            if events:
                with (output / (name + ".jsonl")).open("w") as timeline:
                    for event in events:
                        print(json.dumps(event), file=timeline)
    (output / "processes.json").write_text(json.dumps(summaries, indent=2))
    return summaries


if __name__ == "__main__":
    for summary in replay(*map(Path, sys.argv[1:])):
        print(summary["name"], summary["rc"], summary["states"], summary["coverage"], summary["gaps"])
