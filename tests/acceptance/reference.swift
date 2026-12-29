// Independent CoreGraphics raster and ImageIO decoder on macOS.
import Foundation
import CoreGraphics
import ImageIO

let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
func file(_ name: String) -> URL { root.appendingPathComponent(name) }
func bitmap(_ w: Int, _ h: Int, draw: (CGContext) -> Void) -> [UInt8] {
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8,
                        bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setFillColor(gray: 1, alpha: 1)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
    draw(ctx)
    return Array(UnsafeBufferPointer(start: ctx.data!.assumingMemoryBound(to: UInt8.self), count: w*h*4))
}
func png(_ name: String, _ w: Int, _ h: Int) -> [UInt8] {
    let src = CGImageSourceCreateWithURL(file(name) as CFURL, nil)!
    let image = CGImageSourceCreateImageAtIndex(src, 0, nil)!
    precondition(image.width == w && image.height == h)
    return bitmap(w,h) { $0.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h)) }
}

func bounds(_ pixels: [UInt8], _ width: Int, _ area: [Int], red: Bool = false) -> [Int] {
    var left = width, top = Int.max, right = 0, bottom = 0
    for y in area[1]..<area[3] {
        for x in area[0]..<area[2] {
            let offset = (width*y+x)*4
            if red ? (pixels[offset] > 240 && pixels[offset+1] < 20 && pixels[offset+2] < 20) :
                pixels[offset] < 160 {
                left = min(left,x)
                right = max(right,x+1)
                top = min(top,y)
                bottom = max(bottom,y+1)
            }
        }
    }
    precondition(right > left && bottom > top, "missing ink in \(area)")
    return [left,top,right,bottom]
}

func error(_ a: [Int], _ b: [Int]) -> Int { zip(a,b).map {abs($0-$1)}.max()! }

let cases = [(1, 1, [[45,205,255,415],[308,205,570,436],[45,510,290,640]]),
             (3, 3, [[75,158,340,200],[85,535,140,578]]),
             (11, 3, [[55,600,290,704]])]
for (number, page, regions) in cases {
    let document = CGPDFDocument(file(String(format:"%02d.pdf", number)) as CFURL)!
    let reference = bitmap(600,792) { $0.drawPDFPage(document.page(at: page)!) }
    let actual = Array(try Data(contentsOf:file("\(number).rgba")))
    precondition(actual.count == 600*792*4)
    let hi = bitmap(1200,1584) { ctx in
        ctx.scaleBy(x: 2, y: 2)
        ctx.drawPDFPage(document.page(at: page)!)
    }
    let raster = png("\(number)-2x.png",1200,1584)
    for area in regions {
        let a = bounds(reference,600,area), b = bounds(actual,600,area)
        print("CoreGraphics vs PDFium", number, page, a,b,error(a,b))
        let doubled = area.map { $0*2 }
        let c = bounds(hi,1200,doubled), d = bounds(raster,1200,doubled)
        print("Retina",c,d,error(c,d))
        if number == 3 && area == regions[0] {
            // Courier is unembedded. Report outline differences above,
            // check the location of every non-space cell independently
            // against the 600/1000 em advance, then compare ink centers.
            let formula = "y = x^2 + 03x + 3     (1)"
            for (i, glyph) in formula.enumerated() where glyph != " " {
                let x = 84.0 + Double(i) * 9.6
                for (pixels, scale) in [(reference,1), (actual,1), (hi,2), (raster,2)] {
                    let l = Int(ceil(x * Double(scale)))
                    let r = Int(floor((x + 9.6) * Double(scale)))
                    _ = bounds(pixels, 600*scale, [l, 166*scale, r, 186*scale])
                }
            }
            for k in 0...1 {
                precondition(abs(a[k]+a[k+2]-b[k]-b[k+2]) <= 2)
                precondition(abs(c[k]+c[k+2]-d[k]-d[k+2]) <= 4)
            }
        } else {
            precondition(error(a,b) <= 1 && error(c,d) <= 2)
        }
    }
}
let small = png("formula-0.75.png",240,180)
precondition(small == png("formula-2.png",240,180))
for area in [[92,45,116,90],[54,73,92,114],[116,96,126,144]] {
    // Super/subscript and the main symbol must all be present.
    print("formula ink", bounds(small,240,area))
}
for i in 1...10 {
    let w = i % 2 == 0 ? 480 : 360, h = 840-w
    let actual = bounds(png("\(i).png",w,h),w,[0,0,w,h],red:true)
    let d = error(actual,[60,60,w-60,h-60])
    print("288dpi", i, actual, d)
    precondition(d <= 1)
}
