import AppKit
let folder = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for n in [16, 32, 128] {
    for factor in 1...2 {
        let size = n * factor
        let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil, pixelsWide:size,pixelsHigh:size,bitsPerSample:8,
           samplesPerPixel:4,hasAlpha:true,isPlanar:false,colorSpaceName:.deviceRGB,bytesPerRow:0,bitsPerPixel:0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        let c = NSGraphicsContext.current!.cgContext
        c.scaleBy(x:CGFloat(size)/128,y:CGFloat(size)/128)
        func color(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> NSColor {
            NSColor(srgbRed:r/255,green:g/255,blue:b/255,alpha:1)
        }
        let bg = NSBezierPath(roundedRect:NSRect(x:10,y:10,width:108,height:108),xRadius:25,yRadius:25)
        NSGradient(starting:color(22,76,208),ending:color(58,164,255))!.draw(in:bg,angle:75)
        let wing = NSBezierPath()
        wing.move(to:CGPoint(x:20,y:86))
        wing.curve(to:CGPoint(x:65,y:71),controlPoint1:CGPoint(x:39,y:90),controlPoint2:CGPoint(x:56,y:81))
        wing.curve(to:CGPoint(x:109,y:91),controlPoint1:CGPoint(x:75,y:82),controlPoint2:CGPoint(x:96,y:93))
        wing.line(to:CGPoint(x:65,y:50))
        wing.close()
        NSColor.white.setFill()
        wing.fill()
        let body = NSBezierPath()
        body.move(to:CGPoint(x:27,y:75))
        body.line(to:CGPoint(x:65,y:42))
        body.line(to:CGPoint(x:100,y:75))
        body.line(to:CGPoint(x:100,y:45))
        body.curve(to:CGPoint(x:90,y:35),controlPoint1:CGPoint(x:100,y:39),controlPoint2:CGPoint(x:96,y:35))
        body.line(to:CGPoint(x:37,y:35))
        body.curve(to:CGPoint(x:27,y:45),controlPoint1:CGPoint(x:31,y:35),controlPoint2:CGPoint(x:27,y:39))
        body.close()
        color(189,232,255).setFill()
        body.fill()
        NSGraphicsContext.restoreGraphicsState()
        let name = "icon_\(n)x\(n)" + (factor == 2 ? "@2x" : "") + ".png"
        try bitmap.representation(using:.png,properties:[:])!.write(to:folder.appendingPathComponent(name))
    }
}
