"""Author-controlled scientific miniatures. No parser output or downloaded inputs."""
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
HEADINGS = ["1 Introduction", "2 Methods", "3 Results"]
HARD = {"scan": "Scan", "missing": "Corrupted", "corrupt": "Corrupted"}


def line(x, y, text, size=11, font="F"):
    literal = text.replace("(", r"\(").replace(")", r"\)")
    return f"BT /{font} {size} Tf {x} {y} Td ({literal}) Tj ET\n"


def stream(data, attributes=""):
    if isinstance(data, str):
        data = data.encode("latin1")
    return f"<< {attributes} /Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream"


def raster(scan):
    # RunLength-encoded grayscale. The large scan is a ruled observation sheet
    # with eight bins per row. No font, text or OCR layer.
    side = 8192 if scan else 128
    rows = bytearray()
    for y in range(side):
        for x in range(side // 128):
            dark = y % 256 < 4 or (y % 256 < 125 and 4 < x < 8 + (y // 256 * 7) % 52)
            rows.extend((129, 32 if dark else 242))
    rows.append(128)
    return stream(rows, f"/Type /XObject /Subtype /Image /Width {side} /Height {side} "
                        "/BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /RunLengthDecode")


def make(i, row, *, header=None, reference=None):
    layout = row["layout"]
    hard = layout in HARD
    count = {"long1000": 1000, "mixed200": 200}.get(layout, 1 if hard else 4)
    linked = not hard and layout != "nolink" and i % 2 == 1
    outlined = not hard and i % 3 == 1
    extra_script = 2 <= i <= 8
    cmap = ("4 beginbfchar <44> <4E2D> <45> <6587> <46> <FB01> <47> <0301>" if extra_script
            else "3 beginbfchar <41> <E001> <42> <E002> <43> <FFFD>")
    unit = [0.5, 1.25, 1.5, 2][i-13] if 13 <= i <= 16 else 1
    info = ""
    if not hard and i % 2 == 0:
        info = f'/Title ({row["title"]}) /Author ({row["author"]}; Ben Bell)'
    kids = " ".join(f"{16+2*p} 0 R" for p in range(count))
    objects = [
        "<< /Type /Catalog /Pages 2 0 R " + ("/Outlines 10 0 R" if outlined else "") + " >>",
        f"<< /Type /Pages /Count {count} /Kids [{kids}] >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        raster(layout == "scan"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 6 0 R >>",
        stream("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapType 2 def "
               f"1 begincodespacerange <00> <FF> endcodespacerange {cmap} endbfchar endcmap "
               "CMapName currentdict /CMap defineresource pop end end"),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Missing /Encoding /Identity-H /DescendantFonts [8 0 R] >>",
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Missing /CIDSystemInfo "
        "<< /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>",
        f"<< {info} >>",
        "<< /Type /Outlines /Count 3 /First 11 0 R /Last 13 0 R >>" if outlined else "null",
    ]
    for j, title in enumerate(HEADINGS):
        prev = f"/Prev {10+j} 0 R" if j else ""
        nxt = f"/Next {12+j} 0 R" if j < 2 else ""
        objects.append(f"<< /Parent 10 0 R /Title ({title}) {prev} {nxt} /Dest [{16+j*2} 0 R /Fit] >>"
                       if outlined else "null")
    objects.extend([
        f"<< /Type /Annot /Subtype /Link /Rect [58 310 155 330] /Border [0 0 0] "
        f"/Dest [{16+(count-1)*2} 0 R /XYZ 60 671 null] >>" if linked else "null",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>",
    ])
    rotations = [0, i % 4 * 90, (i+1) % 4 * 90, 0]
    if layout == "rotate" or i == 16:
        rotations = [0, 90, 180, 270]
    for p in range(count):
        angle = rotations[p] if p < 4 else 0
        box = "/CropBox [30 36 570 756]" if p == 1 else ""
        if p == 1 and unit != 1:
            box += f" /UserUnit {unit}"
        annot = "/Annots [14 0 R]" if linked and p == 0 else ""
        objects.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 792] {box} /Rotate {angle} "
                       f"/Resources << /Font << /F 3 0 R /M 7 0 R /U 5 0 R /C 15 0 R >> "
                       f"/XObject << /I 4 0 R >> >> {annot} /Contents {17+2*p} 0 R >>")
        if hard:
            ink = {"scan": "q 600 0 0 792 0 0 cm /I Do Q",
                   "missing": "BT /M 16 Tf 60 640 Td <0001000200030004> Tj ET",
                   "corrupt": line(60, 640, "ABCABCABC", 16, "U")}[layout]
        elif p == 0:
            venue = row["venue"] + " " + row["year"]
            if layout == "math":
                venue = f'arXiv:{row["year"][2:]}06.1010{i%10}v1 [{row["venue"][7:-1]}] 2 Jun {row["year"]}'
            ink = (line(60, 750, header or venue) + line(60, 705, row["title"], 19)
                   + line(60, 673, row["author"] + " and Ben Bell", 13)
                   + line(60, 625, HEADINGS[0], 16) + line(60, 590, row["claim"]))
            if layout == "double":
                # Interleaved content stream, independent expected reading order.
                for k in range(10):
                    y = 568-k*20
                    ink += line(320, y, f"Control {k} retained {100-k*i} observations.")
                    ink += line(60, y, f"Sample {k} recorded {i*k+3} events.")
                ink += line(320, 368, row["result"])
            else:
                ink += line(60, 550, row["result"])
            ink += line(60, 316, "See [1] for details.")
            ink += "q 220 0 0 120 60 156 cm /I Do Q\n" + line(60, 135, "Figure 1. Observations.")
        elif p == 1:
            ink = line(60, 700, HEADINGS[1], 16)
            ink += line(90, 636, f"DATA{i:02}", 20, "C")
            ink += "q 1 0 0 rg 120 480 90 60 re f Q\n"
            ink += line(60, 415, f"Measurements for {row['field']} used paired controls.")
            if layout == "double":
                ink += line(60, 370, "Methode: mesure du débit. Prueba de precisión.")
                if extra_script:
                    # Exercise Unicode extraction separately from font fidelity.
                    ink += line(60, 340, "DE", 12, "U") + line(60, 316, "F", 12, "U")
                    ink += line(60, 292, "eG", 12, "U")
            if layout == "table":
                ink += table(0)
            if layout == "review":
                for k in range(18):
                    ink += line(46, 370-16*k, f"{k+1:03}", 8)
                    ink += line(76, 370-16*k, f"Measured response in group {k}.")
        elif p == 2:
            ink = line(60, 710, HEADINGS[2], 16)
            ink += line(60, 676, row["result"])
            for k in range(14 if layout == "math" else 1):
                ink += line(84, 610-k*23, f"y = x^2 + {i:02}x + 3     ({k+1})", 16, "C")
            ink += "BT /F 18 Tf 98 230 Td (x) Tj /F 11 Tf 6 Ts (2) Tj -5 Ts (i) Tj 0 Ts ET\n"
            if layout == "table":
                ink += table(1)
        elif p == count-1:
            ink = line(60, 710, "References", 16) + line(60, 665, reference or f"[1] A. Stone. Notes on {row['field']}. 2015.")
        else:
            ink = line(60, 680, f"Trial {p} in {row['field']}. Observed count {i*p}.")
            if layout == "mixed200":
                ink += "q 200 0 0 120 60 156 cm /I Do Q\n"
        objects.append(stream(ink))
    pdf = bytearray(b"%PDF-1.7\n")
    offsets = ["0000000000 65535 f "]
    for n, obj in enumerate(objects, 1):
        offsets.append(f"{len(pdf):010} 00000 n ")
        pdf.extend(f"{n} 0 obj\n".encode())
        pdf.extend(obj if isinstance(obj, bytes) else obj.encode())
        pdf.extend(b"\nendobj\n")
    start = len(pdf)
    pdf.extend((f"xref\n0 {len(offsets)}\n" + "\n".join(offsets) +
                f"\ntrailer\n<< /Root 1 0 R /Info 9 0 R /Size {len(offsets)} >>\nstartxref\n{start}\n%%EOF\n").encode())
    return pdf, dict(row, unit=unit, extra_script=extra_script, id=i, pages=count, rotation=rotations[:min(count, 4)], linked=linked, outlined=outlined,
                     downgrade=HARD.get(layout), sha256=hashlib.sha256(pdf).hexdigest(), bytes=len(pdf))


def table(part):
    ink = line(60, 196, "Table 1. " + ("Continued." if part else "Counts."))
    for y in (180, 156, 96):
        ink += f"60 {y} 220 1 re f\n"
    for k, label in enumerate(["Trial          Count", f"{1+2*part}                32", f"{2+2*part}                45"]):
        ink += line(68, 163-24*k, label, 11, "C")
    return ink


def generate(root):
    samples = []
    for i, row in enumerate(json.loads((HERE / "gold.json").read_text()), 1):
        pdf, entry = make(i, row)
        samples.append(entry)
        path = root / f"{i:02}.pdf"
        with path.open("xb") as target:
            target.write(pdf)
        path.chmod(0o400)
    assert len({s["sha256"] for s in samples}) == len(samples) == 24
    assert json.loads((HERE / "gold.json").read_text()) == samples, "fixture drift"
    return samples
