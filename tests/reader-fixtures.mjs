// Deterministic PDF 1.7 fixtures. Only the small geometry samples are checked in.
import { mkdirSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";

function fixture(count, page, extra) {
  const kids = Array.from({ length: count }, (_, i) => `${i + 3} 0 R`).join(" ");
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    `<< /Type /Pages /Count ${count} /Kids [${kids}] >>`,
    ...Array.from({ length: count }, (_, i) => `<< /Type /Page /Parent 2 0 R ${page(i)} >>`),
    ...extra,
  ];
  let pdf = "%PDF-1.7\n";
  const offsets = ["0000000000 65535 f"];
  objects.forEach((body, i) => {
    offsets.push(String(pdf.length).padStart(10, "0") + " 00000 n");
    pdf += `${i + 1} 0 obj\n${body}\nendobj\n`;
  });
  return pdf + `xref\n0 ${offsets.length}\n${offsets.join("\r\n")}\r\n` +
    `trailer\n<< /Root 1 0 R /Size ${offsets.length} >>\nstartxref\n${pdf.length}\n%%EOF\n`;
}

function stream(content) {
  return `<< /Length ${content.length} >>\nstream\n${content}endstream`;
}

// Page 2 and its indirect decimal are in a Flate-compressed object stream.
// Page 3 is superseded by a classic incremental xref after the xref stream.
function revisions() {
  let data = "%PDF-1.7\n";
  const offsets = [];
  function add(id, body) {
    offsets[id] = data.length;
    data += id+" 0 obj\n"+body+"\nendobj\n";
  }
  const leaf = unit => "<< /Type /Page /Parent 2 0 R /Contents 7 0 R /UserUnit "+unit+" >>";
  add(1,"<< /Type /Catalog /Pages 2 0 R >>");
  add(2,"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] /Resources << >> " +
    "/MediaBox [0 0 340 440] /CropBox [10 20 310 420] /Rotate 90 >>");
  add(3,leaf("1.25"));
  add(5,leaf("2.25"));
  add(7,stream("% /UserUnit 42\n1 0 0 rg 70 240 60 80 re f\n"));
  const page = leaf("6 0 R")+" ";
  const header = "4 0 6 "+page.length+" ";
  const compressed = deflateSync(header+page+"1.5").toString("latin1");
  add(8,"<< /Type /ObjStm /N 2 /First "+header.length+" /Filter /FlateDecode /Length "+
    compressed.length+" >>\nstream\n"+compressed+"\nendstream");
  const previous = data.length;
  offsets[9] = previous;
  const xref = Buffer.alloc(70);
  for (let i=0;i<10;i++) {
    const packed = i===4 || i===6;
    xref[i*7] = packed ? 2 : i===0 ? 0 : 1;
    xref.writeUInt32BE(packed ? 8 : offsets[i] ?? 0,i*7+1);
    xref.writeUInt16BE(i===0 ? 65535 : i===6 ? 1 : 0,i*7+5);
  }
  add(9,"<< /Type /XRef /Size 10 /Root 1 0 R /W [1 4 2] /Length 70 >>\nstream\n"+
    xref.toString("latin1")+"\nendstream");
  data += "startxref\n"+previous+"\n%%EOF\n";
  add(5,leaf("1.75"));
  const latest = data.length;
  data += "xref\n5 1\n"+String(offsets[5]).padStart(10,"0")+" 00000 n\r\n"+
    "trailer\n<< /Size 10 /Root 1 0 R /Prev "+previous+" >>\nstartxref\n"+latest+"\n%%EOF\n";
  return Buffer.from(data,"latin1");
}

if (process.argv.includes("--units")) {
  writeFileSync("tests/revisions.pdf", revisions());
  const units = fixture(3, i => "/MediaBox [0 0 340 440] /CropBox [10 20 310 420] /Rotate 90 " +
    "/Resources << /UserUnit 77 /Note (Ignore /UserUnit 9) >> /Contents 6 0 R " +
    ["/UserUnit 2", "", "/UserUnit 7 0 R"][i], [
    stream("1 0 0 rg 70 240 60 80 re f\n0 0 1 rg 160 180 50 40 re f\n0 1 0 rg 300 410 10 10 re f\n"),
    "2",
  ]);
  writeFileSync("tests/units.pdf", units);
}

mkdirSync("target", { recursive: true });
const long = fixture(10000, i =>
  `/MediaBox [0 0 612 792] /Resources << >> /Contents ${10003 + (i % 2)} 0 R`,
  ["0 0 1", "1 0 0"].map(rgb => stream(rgb + " rg 0 0 612 792 re f\n")));
writeFileSync("target/reader-long.pdf", long);
