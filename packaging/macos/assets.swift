// Renders the macOS release art with CoreGraphics and CoreText only, run by `cargo xtask
// release` as `swift assets.swift <command> ...`:
//
//   iconset <icon.png> <out.iconset>      the app icon at every size iconutil wants, inset
//                                         to macOS's 824/1024 icon grid with its shadow
//   background <fonts dir> <out folder>   the disk image's window art as background.png and
//                                         background@2x.png (660 x 400 points)
//
// Colours and type follow plan/design (the builder's light theme, IBM Plex Sans), and the
// arrow is the dissolving-cell progress bar from the icon: sparse grey cells that thicken
// and turn into solid blue.

import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

let width = 660
let height = 400

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func color(_ hex: UInt32) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
        green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: 1
    )
}

func makeContext(_ pixelWidth: Int, _ pixelHeight: Int) -> CGContext {
    guard
        let context = CGContext(
            data: nil, width: pixelWidth, height: pixelHeight, bitsPerComponent: 8,
            bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { fail("cannot create a \(pixelWidth) x \(pixelHeight) bitmap") }
    context.interpolationQuality = .high
    return context
}

func writePNG(_ context: CGContext, to path: String, dpi: Double) {
    guard let image = context.makeImage(),
        let destination = CGImageDestinationCreateWithURL(
            URL(fileURLWithPath: path) as CFURL, UTType.png.identifier as CFString, 1, nil)
    else { fail("cannot write \(path)") }
    let properties: [CFString: Any] = [
        kCGImagePropertyDPIWidth: dpi, kCGImagePropertyDPIHeight: dpi,
    ]
    CGImageDestinationAddImage(destination, image, properties as CFDictionary)
    if !CGImageDestinationFinalize(destination) { fail("cannot write \(path)") }
}

func loadImage(_ path: String) -> CGImage {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
        let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { fail("cannot read \(path)") }
    return image
}

// MARK: iconset

func makeIconset(icon: String, out: String) {
    let image = loadImage(icon)
    try? FileManager.default.removeItem(atPath: out)
    try! FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)
    for points in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let pixels = points * scale
            let context = makeContext(pixels, pixels)
            let side = CGFloat(pixels)
            let artwork = side * 824 / 1024
            let inset = (side - artwork) / 2
            context.setShadow(
                offset: CGSize(width: 0, height: -side * 10 / 1024), blur: side * 20 / 1024,
                color: CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.30))
            context.draw(image, in: CGRect(x: inset, y: inset, width: artwork, height: artwork))
            let suffix = scale == 2 ? "@2x" : ""
            writePNG(context, to: "\(out)/icon_\(points)x\(points)\(suffix).png", dpi: 72)
        }
    }
}

// MARK: background

struct Generator {
    var state: UInt64
    mutating func next() -> Double {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Double(state >> 11) / Double(1 << 53)
    }
}

func font(_ name: String, _ size: CGFloat) -> CTFont {
    CTFontCreateWithName(name as CFString, size, nil)
}

/// Draws `string` centred on pixel column `x`, its baseline `baseline` pixels above the
/// bottom edge.
func drawText(
    _ context: CGContext, _ string: String, centre x: CGFloat, baseline: CGFloat, font: CTFont,
    color: CGColor
) {
    let attributes: [NSAttributedString.Key: Any] = [
        NSAttributedString.Key(kCTFontAttributeName as String): font,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
    ]
    let line = CTLineCreateWithAttributedString(
        NSAttributedString(string: string, attributes: attributes))
    let textWidth = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
    context.textMatrix = .identity
    context.textPosition = CGPoint(x: x - textWidth / 2, y: baseline)
    CTLineDraw(line, context)
}

func makeBackground(fonts: String, out: String) {
    for name in ["IBMPlexSans-Regular", "IBMPlexSans-SemiBold"] {
        let url = URL(fileURLWithPath: "\(fonts)/\(name).ttf") as CFURL
        if !CTFontManagerRegisterFontsForURL(url, .process, nil) { fail("cannot load \(name)") }
    }
    try! FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)
    for scale in 1...2 {
        let s = CGFloat(scale)
        let context = makeContext(width * scale, height * scale)
        // Layout is in points from the top-left; these map to bitmap pixels.
        func rect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> CGRect {
            CGRect(x: x * s, y: (CGFloat(height) - y - h) * s, width: w * s, height: h * s)
        }

        // The light theme's bg, with its chrome tone as a header band.
        context.setFillColor(color(0xF3F5F7))
        context.fill(rect(0, 0, CGFloat(width), CGFloat(height)))
        context.setFillColor(color(0xEAEEF2))
        context.fill(rect(0, 0, CGFloat(width), 92))
        context.setFillColor(color(0xD9DEE4))
        context.fill(rect(0, 92, CGFloat(width), 1))

        func text(_ string: String, baseline y: CGFloat, face: String, size: CGFloat, hex: UInt32) {
            drawText(
                context, string, centre: CGFloat(width) / 2 * s,
                baseline: (CGFloat(height) - y) * s, font: font(face, size * s),
                color: color(hex))
        }
        text("Install AnyGenesis", baseline: 48, face: "IBMPlexSans-SemiBold", size: 22, hex: 0x15191F)
        text(
            "Drag the app onto Applications", baseline: 72, face: "IBMPlexSans-Regular",
            size: 13, hex: 0x59626E)
        text(
            "First launch: right-click AnyGenesis, then choose Open.", baseline: 366,
            face: "IBMPlexSans-Regular", size: 12, hex: 0x59626E)
        text(
            "Your builds include your ROM, so keep them to yourself.", baseline: 384,
            face: "IBMPlexSans-Regular", size: 12, hex: 0x59626E)

        // The dissolving-cell arrow between the two icons (centred at x 180 and 480).
        var random = Generator(state: 0xA17E_6E51)
        let columns = 17
        let headStart = 12
        let pitch: CGFloat = 9.5
        let originX = CGFloat(width) / 2 - CGFloat(columns) * pitch / 2
        let centreY: CGFloat = 196
        let primary: [CGFloat] = [0x17, 0x69, 0xAA]
        let control: [CGFloat] = [0x8A, 0x94, 0xA0]
        for column in 0..<columns {
            let t = CGFloat(column) / CGFloat(columns - 1)
            let solid = column >= headStart
            let half = solid ? 4 - (column - headStart) : 1
            for row in -half...half {
                if !solid && random.next() > 0.22 + 0.9 * pow(t, 0.8) { continue }
                let cell = solid ? 7 : 7 * (0.5 + 0.5 * t)
                let mix = solid ? 1 : min(1, t * 1.3)
                let rgb = (0..<3).map { (control[$0] + (primary[$0] - control[$0]) * mix) / 255 }
                context.setFillColor(CGColor(srgbRed: rgb[0], green: rgb[1], blue: rgb[2], alpha: 1))
                let cx = originX + CGFloat(column) * pitch + pitch / 2
                let cy = centreY + CGFloat(row) * pitch
                context.fill(rect(cx - cell / 2, cy - cell / 2, cell, cell))
            }
        }

        let suffix = scale == 2 ? "@2x" : ""
        writePNG(context, to: "\(out)/background\(suffix).png", dpi: 72 * Double(scale))
    }
}

// MARK: main

let arguments = CommandLine.arguments
guard arguments.count >= 4 else {
    fail("usage: assets.swift iconset <icon.png> <out.iconset> | background <fonts dir> <out folder>")
}
switch arguments[1] {
case "iconset": makeIconset(icon: arguments[2], out: arguments[3])
case "background": makeBackground(fonts: arguments[2], out: arguments[3])
default: fail("unknown command \(arguments[1])")
}
