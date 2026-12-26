"""Run from the repo root with ReportLab 4.4.10, then run generate.swift."""
from pathlib import Path
from reportlab.lib.pdfencrypt import StandardEncryption
from reportlab.pdfgen.canvas import Canvas

root = Path(__file__).parent


def generate(name, encryption=None):
    pdf = Canvas(str(root / f"reportlab-{name}.pdf"), pagesize=(400, 300),
                 invariant=True, encrypt=encryption)
    # A literal /Encrypt outside the trailer must never trigger the policy.
    pdf.setTitle("PDFX /Encrypt test")
    pdf.setFillColorRGB(0, 0, 1)
    pdf.rect(100, 50, 200, 200, stroke=0, fill=1)
    pdf.save()


generate("plain")
for kind, password in [("empty", ""), ("user", "reader")]:
    for copy in [True, False]:
        generate(f"{kind}-{'allow' if copy else 'deny'}",
                 StandardEncryption(password, ownerPassword="owner", canCopy=copy, strength=128))
