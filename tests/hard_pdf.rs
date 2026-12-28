//! Generated, harmless PDFium inputs shared by native index and loopback tests.
use pdfx_pdf_worker::sha256;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub struct Sample {
    pub path: PathBuf,
    digest: String,
    modified: SystemTime,
}

impl Sample {
    pub fn write(dir: &Path, name: &str, bytes: &[u8]) -> Self {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        Self::capture(path)
    }
    pub fn capture(path: PathBuf) -> Self {
        let digest = sha256(&fs::read(&path).unwrap());
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        Self {
            path,
            digest,
            modified,
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        assert_eq!(self.digest, sha256(&fs::read(&self.path).unwrap()));
        assert_eq!(
            self.modified,
            fs::metadata(&self.path).unwrap().modified().unwrap()
        );
        println!(
            "preserved {:?} {} mtime_ns={}",
            self.path.file_name().unwrap(),
            self.digest,
            self.modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
    }
}

pub fn pdf(pages: &[(u16, &str)]) -> Vec<u8> {
    pdf_with_font(pages, "Helvetica")
}

pub fn pdf_with_font(pages: &[(u16, &str)], font: &str) -> Vec<u8> {
    let stream = |s: &str| format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len());
    let kids = (0..pages.len())
        .map(|i| format!("{} 0 R ", 9 + i * 2))
        .collect::<String>();
    let mut objects=vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>",pages.len()),
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} >>"),
        "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /ASCIIHexDecode /Length 9 >>\nstream\nEE2288CC>\nendstream".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 6 0 R >>".into(),
        stream("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange 7 beginbfchar <41> <E001> <42> <E002> <43> <FFFD> <44> <4E2D> <45> <6587> <46> <2211> <47> <03B1> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end"),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Missing /Encoding /Identity-H /DescendantFonts [8 0 R] >>".into(),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Missing /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>".into()
    ];
    for &(angle, content) in pages {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {angle} /Resources << /Font << /F 3 0 R /U 5 0 R /M 7 0 R >> /XObject << /I 4 0 R >> >> /Contents {} 0 R >>",objects.len()+2));
        objects.push(stream(content));
    }
    let mut pdf = String::from("%PDF-1.7\n");
    let size = objects.len() + 1;
    let mut offsets = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        offsets.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let start = pdf.len();
    pdf.push_str(&format!(
        "{offsets}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    ));
    pdf.into_bytes()
}
