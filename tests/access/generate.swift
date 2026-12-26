// Run after generate.py. Use only synthetic fixture credentials for verification.
import Foundation
import CoreGraphics

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
func generate(_ name: String, _ options: [CFString: Any] = [:]) {
    if CommandLine.arguments.contains("--verify") { return }
    var box = CGRect(x: 0, y: 0, width: 400, height: 300)
    let url = root.appendingPathComponent("quartz-\(name).pdf")
    let context = CGContext(url as CFURL, mediaBox: &box, options as CFDictionary)!
    context.beginPDFPage(nil)
    context.setFillColor(gray: 0, alpha: 1)
    context.fill(CGRect(x: 100, y: 50, width: 200, height: 200))
    context.endPDFPage()
    context.closePDF()
}

generate("plain")
for (kind, password) in [("empty", ""), ("user", "reader")] {
    for copy in [true, false] {
        let name = "\(kind)-\(copy ? "allow" : "deny")"
        generate(name, [kCGPDFContextOwnerPassword: "owner",
                        kCGPDFContextUserPassword: password,
                        kCGPDFContextAllowsCopying: copy])
        for generator in ["quartz", "reportlab"] {
            let url = root.appendingPathComponent("\(generator)-\(name).pdf")
            let doc = CGPDFDocument(url as CFURL)!
            precondition(doc.isEncrypted && doc.isUnlocked == password.isEmpty)
            if !doc.isUnlocked { precondition(doc.unlockWithPassword(password)) }
            precondition(doc.allowsCopying == copy)
            print(url.lastPathComponent, "encrypted", doc.isEncrypted, "copy", doc.allowsCopying)
        }
    }
}
for generator in ["quartz", "reportlab"] {
    let url = root.appendingPathComponent("\(generator)-plain.pdf")
    let doc = CGPDFDocument(url as CFURL)!
    precondition(!doc.isEncrypted && doc.isUnlocked && doc.allowsCopying)
    print(url.lastPathComponent, "plain")
}
