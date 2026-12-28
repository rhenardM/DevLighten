// Draws the application icon: `Icon <directory.iconset>`
import AppKit

let out = CommandLine.arguments[1]
for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let px = size * scale
        let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        let u = CGFloat(px) / 100
        let tile = NSBezierPath(roundedRect: NSRect(x: 10 * u, y: 10 * u, width: 80 * u, height: 80 * u), xRadius: 18 * u, yRadius: 18 * u)
        NSColor(red: 0.05, green: 0.38, blue: 0.36, alpha: 1).setFill()
        tile.fill()
        // A broom: handle, collar, bristles.
        let t = NSAffineTransform()
        t.translateX(by: 50 * u, yBy: 50 * u)
        t.rotate(byDegrees: -35)
        t.concat()
        NSColor(red: 0.96, green: 0.90, blue: 0.78, alpha: 1).setFill()
        NSBezierPath(roundedRect: NSRect(x: -2.5 * u, y: -2 * u, width: 5 * u, height: 36 * u), xRadius: 2.5 * u, yRadius: 2.5 * u).fill()
        NSColor(red: 0.95, green: 0.71, blue: 0.25, alpha: 1).setFill()
        let b = NSBezierPath()
        b.move(to: NSPoint(x: -7 * u, y: -6 * u))
        b.line(to: NSPoint(x: 7 * u, y: -6 * u))
        b.line(to: NSPoint(x: 15 * u, y: -30 * u))
        b.line(to: NSPoint(x: -15 * u, y: -30 * u))
        b.close()
        b.fill()
        NSColor(red: 0.88, green: 0.36, blue: 0.27, alpha: 1).setFill()
        NSBezierPath(rect: NSRect(x: -8 * u, y: -7 * u, width: 16 * u, height: 6 * u)).fill()
        NSGraphicsContext.restoreGraphicsState()
        let name = "icon_\(size)x\(size)\(scale == 2 ? "@2x" : "").png"
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)/\(name)"))
    }
}
