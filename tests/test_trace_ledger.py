"""Synthetic log fixtures only. Never start WK or post input."""
import csv
import json
from pathlib import Path
import tempfile
import unittest

from trace_ledger import ledger, replay


def landing(target=9999):
    color = "0,0,255,255" if target == 9999 else "255,0,0,255"
    return dict(mode="hide", percent=329, cycle=1, target=target, elapsed=740,
                changes=[["hidden", 36], ["visible", 696]], initial=100, top=100,
                inset=20, nav=f"{target} / 10000", actual=f"第 {target} 页",
                rgba=color, actualRgba=color)


def line(raw):
    return "WebView smoke: landing " + json.dumps(raw)


def signal(turn, data, seq, source="WK"):
    return "TRACE " + json.dumps(dict(seq=seq, lost=0, source=source, turn=turn, data=data))


def recorded():
    events = [signal(0, dict(kind="installed", ms=101), 0, "NS")]

    def wk(turn, kind, **fields):
        seq = len(events)
        events.append(signal(turn, dict(turn=turn, kind=kind, seq=seq-1, lost=0, t=seq, **fields), seq))

    wk(0, "resolution", step=1)
    for i in range(2):
        if i:
            wk(1, "button", action="prev")
            wk(1, "call", call="jump")
            wk(1, "sync", top=100)
            wk(1, "scroll", top=100)
        for j in range(5):
            a = 10*i + j
            wk(i, "clock", anchor=i, a=a, b=a+1, ms=a+100.5)
    return events + [line(landing()), "TRACE_END " + json.dumps(dict(count=len(events), lost=0))]


class LedgerTest(unittest.TestCase):
    def test_absent_and_null_survive_export_and_do_not_abort(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            names = ["9-raw-hide-1", "9-raw-hide-2", "9-raw-hide-3"]
            (d / "plan").write_text("\n".join(names))
            for n, name in enumerate(names[:2]):
                bad = landing()
                if n:
                    bad["inset"] = None
                else:
                    del bad["inset"]
                (d / (name + ".log")).write_text(line(bad) + "\n" + line(landing(10000)))
            (d / "runs.jsonl").write_text(json.dumps(dict(name=names[0], rc=1)) + '\n{"rc":')
            runs = replay(d, d / "plan", d / "ledger")
            with (d / "ledger/turns.csv").open() as f:
                rows = list(csv.DictReader(f))
            self.assertEqual(len(rows), 36)
            for i in (0, 12):
                self.assertEqual(rows[i]["state"], "fail")
                self.assertEqual(rows[i]["failures"], "['inset']")
                self.assertEqual(rows[i+1]["state"], "pass")
                raw = json.loads(rows[i]["landing"])
                self.assertEqual("inset" in raw, i == 12)
                self.assertEqual(rows[i]["inset_present"], str(i == 12))
                self.assertIsNone(raw.get("inset"))
            self.assertFalse(runs[2]["launched"])
            self.assertEqual(runs[2]["states"], {"not-started": 12})

    def test_interrupted_raw_scroll_is_not_a_timeout(self):
        lines = [line(landing()), "WebView smoke: turn to 10000 visible scrollTop 100 current 10000 / 10000"]
        rows, summary, _ = ledger("9-raw-hide-1", lines, -15, False)
        self.assertEqual(summary["states"], {"pass": 1, "interrupted": 1, "not-started": 10})
        self.assertNotIn("landing", rows[1])

    def test_cut_preserves_first_deviation_and_neighbours(self):
        lines = recorded()[:-1]
        for kind in ("button", "sync", "wheel", "scroll", "scroll"):
            seq = len(lines)-1
            lines.append(signal(2, dict(kind=kind, turn=2, seq=seq-1, lost=0, t=seq,
                                        first=kind == "scroll" and lines[-1].find("wheel") >= 0), seq))
        rows, summary, events = ledger("9-obs-hide-1", lines + ['TRACE {"seq":'], -15, True)
        self.assertEqual([r["state"] for r in rows[:3]], ["pass", "interrupted", "not-started"])
        self.assertEqual(summary["coverage"], "incomplete")
        first = next(i for i, e in enumerate(events) if e["data"].get("first"))
        self.assertEqual([e["data"]["kind"] for e in events[first-1:first+2]], ["wheel", "scroll", "scroll"])

    def test_clock_sequence_trailer_and_monitor_gaps(self):
        good = recorded()
        _, summary, events = ledger("9-obs-hide-1", good, 0, True)
        self.assertEqual(summary["coverage"], "window only")
        self.assertEqual(summary["calibration"]["points"][0]["uncertainty_ms"], 1.5)
        self.assertEqual(events[0]["wk_ms"], 1)
        for cut in (0, 1, 3, 7, -1):
            broken = good.copy()
            del broken[cut]
            _, summary, _ = ledger("9-obs-hide-1", broken, 0, True)
            self.assertEqual(summary["coverage"], "incomplete")
        good[-1] = good[-1].replace('"lost": 0', '"lost": 1')
        self.assertEqual(ledger("9-obs-hide-1", good, 0, True)[1]["coverage"], "incomplete")

    def test_ids_survive_duplicates_gaps_and_invalid_records(self):
        start = lambda i: 'WebView smoke: start ' + json.dumps({"id": i})
        lines = [
            start(1), line(landing() | {"id": 1}), line(landing() | {"id": 1, "inset": None}),
            start(2), line(landing(10000) | {"id": None}), start(3),
            line(landing() | {"id": 3, "cycle": 2})]
        rows, result, _ = ledger("9-raw-hide-1", lines, 1, False)
        self.assertEqual([r["state"] for r in rows[:4]], ["fail", "interrupted", "pass", "not-started"])
        self.assertEqual(rows[0]["failures"], ["duplicate"])
        self.assertIsNone(json.loads(rows[0]["duplicates"])[0][1]["inset"])
        self.assertIn("invalid line 5", result["gaps"])
        self.assertIn("in-flight turn 2", result["gaps"])

    def test_legacy_landing_does_not_fill_gap(self):
        rows, _, _ = ledger("9-raw-hide-1", [line(landing(10000))], 1, False)
        self.assertEqual([r["state"] for r in rows[:2]], ["not-started", "pass"])

    def test_original_limits(self):
        for change in (dict(elapsed=18000), dict(inset=24), dict(inset=True),
                       dict(changes=[["hidden", 49], ["visible", 700]]),
                       dict(changes=[["hidden", 35], ["visible", 736]]),
                       dict(actualRgba=None), dict(top=101)):
            rows, _, _ = ledger("9-raw-hide-1", [line(landing() | change)], 1, False)
            self.assertEqual(rows[0]["state"], "fail", change)


if __name__ == "__main__":
    unittest.main()
