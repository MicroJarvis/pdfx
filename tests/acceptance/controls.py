"""Independent publication/name labels and isolated scoring fault controls."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from fixtures import HERE, make
from score import REPORT

# Header, expected publication and date, byline, first surname, reference year.
VARIANTS = [
    ("ICRA 2024 dataset", None, None, "Alice Stone", "stone", 2015),
    ("ICDAR 2019 dataset", None, None, "Alan Smith", "smith", 2016),
    ("ICRA 2024 dataset description", None, None, "A. Stone", "stone", 2015),
    ("ICDAR 2019: Benchmark.", None, None, "Alice van der Maaten", "van der maaten", 2011),
    ("ICRA 2024 (challenge)", None, None, "Alice Stone and Ben Bell", "stone", 2018),
    ("ICDAR 2019 code repository", None, None, "Stone, A.", "stone", 2012),
    ("Published in ICRA 2024", "ICRA", 2024, "van der Maaten, L.", "van der maaten", 2014),
    ("Proceedings of ICDAR 2019", "ICDAR", 2019, "J. P. de Vries", "de vries", 2017),
]


def generate_variants(root, sample):
    root.mkdir()
    labels = []
    for i, (header, _, _, author, _, year) in enumerate(VARIANTS, 25):
        ref = f"[1] {author.rstrip('.')}. Notes on shapes. {year}."
        pdf, label = make(i, sample, header=header, reference=ref)
        path = root / f"{i}.pdf"
        with path.open("xb") as f:
            f.write(pdf)
        path.chmod(0o400)
        labels.append(label)
    assert len({label["sha256"] for label in labels}) == len(labels) == 8
    (root / "variants.json").write_text(json.dumps(labels, indent=2))


def check_variants(root):
    for i, (header, venue, date, _, surname, year) in enumerate(VARIANTS, 25):
        data = json.loads((root / f"{i}.json").read_text())
        assert header in data["text"][0].splitlines(), (i, data["text"][0])
        assert data["metadata"][1:] == [venue, date], (i, data["metadata"])
        ref, = data["references"]
        mention, = data["mentions"]
        assert (ref["authors"], ref["year"]) == ([surname], year), (i, ref)
        assert mention["confirmed"] and mention["confidence"] >= .75 and mention["text"] == "[1]"
        assert ref["mentions"] == [mention["id"]] and mention["referenceIds"] == [ref["id"]]
        print("variant", i, header, venue, date, surname, year, flush=True)


def controls(root):
    score = [sys.executable, "-B", HERE / "score.py"]
    project = ["node", HERE / "project.mjs"]
    replay = ["cargo", "test", "--locked", "-p", "pdfx", "--bin", "pdfx",
              "agent_tests::golden::replay_snapshot_epochs", "--", "--ignored", "--exact"]
    original = REPORT.read_text()
    first, = [line for line in original.splitlines() if line.startswith("| 01 ·")]
    second, = [line for line in original.splitlines() if line.startswith("| 02 ·")]
    changes = {
        "offset": (original.replace(first, first.replace("/ 2 |", "/ 3 |"))
                   .replace(second, second.replace("/ 2 |", "/ 1 |")), "report row 1:"),
        "missing": (original.replace(first, ""), "report row count"),
        "duplicate": (original.replace(second, first), "report row 2:"),
        "degraded": (original.replace("| Scan |", "| Corrupted |"), "report row 22:"),
        "total": (original.replace("合计 68/68", "合计 69/69"), "report entity total"),
    }
    for case in ["clean", "references", "epoch", *changes]:
        with tempfile.TemporaryDirectory(dir=root.parent) as tmp:
            copy = Path(tmp)
            for i in range(1, 25):
                shutil.copyfile(root / f"{i}.json", copy / f"{i}.json")
            shutil.copytree(root / "companions", copy / "companions")
            report, diagnostic = changes.get(case, (original, ""))
            (copy / "report.md").write_text(report)
            if case in ("references", "epoch"):
                path = copy / ("22.json" if case == "references" else "1.json")
                data = json.loads(path.read_text())
                if case == "references":
                    data["references"] = [{"id": "fiction"}]
                    diagnostic = "degraded references in 22"
                else:
                    data["targets"]["anchors"][0]["epoch"] = 2
                    diagnostic = "snapshot epoch"
                path.write_text(json.dumps(data))
            commands = {"score": [*score, copy, copy / "report.md"]}
            if case in ("clean", "epoch"):
                commands.update(project=[*project, copy], rust=replay)
            for name, args in commands.items():
                result = subprocess.run(args, env=dict(os.environ, PDFX_GOLDEN_ROOT=tmp),
                                        capture_output=True, text=True, timeout=60)
                output = result.stdout + result.stderr
                expected = (101 if name == "rust" else 1) if diagnostic else 0
                reason = next((line for line in output.splitlines()
                               if diagnostic and diagnostic in line and
                               line.startswith(("AssertionError", "assertion `left == right` failed"))), "")
                print(case, name, "exit", result.returncode, reason, flush=True)
                assert result.returncode == expected and (not diagnostic or reason), output[-2500:]
                if name == "rust" and not diagnostic:
                    assert "test result: ok. 1 passed" in output, output[-2500:]


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("assertions required")
    controls(Path(sys.argv[1]))
