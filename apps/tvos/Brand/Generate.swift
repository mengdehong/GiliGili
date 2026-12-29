// macOS build tool. The Android vectors remain the single source of artwork.
import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

struct BrandError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw BrandError(message) }
}

func color(_ hex: String) throws -> CGColor {
    try require(hex.count == 7 && hex.first == "#", "expected opaque RGB source color")
    guard let value = UInt32(hex.dropFirst(), radix: 16),
          let space = CGColorSpace(name: CGColorSpace.sRGB),
          let result = CGColor(colorSpace: space, components: [
            CGFloat((value >> 16) & 255) / 255, CGFloat((value >> 8) & 255) / 255,
            CGFloat(value & 255) / 255, 1
          ]) else { throw BrandError("invalid source color") }
    return result
}

// The source currently uses uppercase M/L/H/V/C/A/Z. Fail on new syntax rather
// than silently losing artwork. Circular arcs are converted to cubic segments.
struct VectorPath {
    let tokens: [String]
    var index = 0

    init(_ source: String) throws {
        let pattern = "[A-Za-z]|[-+]?(?:[0-9]*\\.[0-9]+|[0-9]+\\.?[0-9]*)(?:[eE][-+]?[0-9]+)?"
        let regex = try NSRegularExpression(pattern: pattern)
        let range = NSRange(source.startIndex..., in: source)
        tokens = regex.matches(in: source, range: range).map {
            String(source[Range($0.range, in: source)!])
        }
        let remainder = regex.stringByReplacingMatches(in: source, range: range, withTemplate: "")
        try require(remainder.allSatisfy { $0.isWhitespace || $0 == "," }, "unsupported vector syntax")
    }

    mutating func number() throws -> CGFloat {
        guard index < tokens.count, let value = Double(tokens[index]), value.isFinite else {
            throw BrandError("missing vector coordinate")
        }
        index += 1
        return CGFloat(value)
    }

    mutating func point() throws -> CGPoint {
        let x = try number()
        return CGPoint(x: x, y: try number())
    }

    mutating func make() throws -> CGPath {
        let result = CGMutablePath()
        var command = ""
        var current = CGPoint.zero
        var start = CGPoint.zero
        while index < tokens.count {
            if tokens[index].first?.isLetter == true {
                command = tokens[index]
                index += 1
            }
            switch command {
            case "M":
                current = try point(); start = current
                result.move(to: current); command = "L"
            case "L": current = try point(); result.addLine(to: current)
            case "H": current.x = try number(); result.addLine(to: current)
            case "V": current.y = try number(); result.addLine(to: current)
            case "C":
                let first = try point(), second = try point()
                current = try point()
                result.addCurve(to: current, control1: first, control2: second)
            case "A":
                let rx = try number(), ry = try number(), rotation = try number()
                let large = try number(), sweep = try number(), end = try point()
                try require(rx > 0 && rx == ry && rotation == 0 &&
                    (large == 0 || large == 1) && (sweep == 0 || sweep == 1),
                    "source arc must be an unrotated circle")
                circularArc(result, from: current, to: end, radius: Double(rx),
                            large: large == 1, sweep: sweep == 1)
                current = end
            case "Z": result.closeSubpath(); current = start; command = ""
            default: throw BrandError("unsupported vector command")
            }
        }
        return result
    }
}

func circularArc(_ path: CGMutablePath, from: CGPoint, to: CGPoint,
                 radius: Double, large: Bool, sweep: Bool) {
    let dx = Double(to.x - from.x), dy = Double(to.y - from.y)
    let chord = hypot(dx, dy)
    guard chord > 0 else { return }
    let r = max(radius, chord / 2)
    let offset = sqrt(max(0, r * r - chord * chord / 4)) / chord * (large == sweep ? -1 : 1)
    let cx = Double(from.x + to.x) / 2 - dy * offset
    let cy = Double(from.y + to.y) / 2 + dx * offset
    var angle = atan2(Double(from.y) - cy, Double(from.x) - cx)
    var delta = atan2(Double(to.y) - cy, Double(to.x) - cx) - angle
    if sweep && delta < 0 { delta += 2 * .pi }
    if !sweep && delta > 0 { delta -= 2 * .pi }
    let count = max(1, Int(ceil(abs(delta) / (.pi / 2))))
    let step = delta / Double(count)
    func point(_ x: Double, _ y: Double) -> CGPoint {
        CGPoint(x: CGFloat(cx + r * x), y: CGFloat(cy + r * y))
    }
    for segment in 0..<count {
        let next = angle + step, k = 4 / 3.0 * tan(step / 4)
        let first = point(cos(angle) - k * sin(angle), sin(angle) + k * cos(angle))
        let second = point(cos(next) + k * sin(next), sin(next) - k * cos(next))
        path.addCurve(to: segment == count - 1 ? to : point(cos(next), sin(next)),
                      control1: first, control2: second)
        angle = next
    }
}

struct Shape {
    let path: CGPath
    let fill: CGColor
    let plate: Bool
}

final class Artwork: NSObject, XMLParserDelegate {
    var shapes: [Shape] = []
    var viewport = CGSize.zero
    var gradient: [CGColor] = []
    var bannerHeight: CGFloat = 0
    var bannerIconHeight: CGFloat = 0
    private var transforms: [CGAffineTransform] = [.identity]
    private var failure: Error?

    func read(_ path: String) throws {
        guard let parser = XMLParser(contentsOf: URL(fileURLWithPath: path)) else {
            throw BrandError("cannot read brand source XML")
        }
        parser.shouldResolveExternalEntities = false
        parser.delegate = self
        let valid = parser.parse()
        if let failure { throw failure }
        try require(valid, "cannot parse brand source XML")
    }

    func parser(_ parser: XMLParser, didStartElement name: String, namespaceURI: String?,
                qualifiedName: String?, attributes a: [String: String]) {
        do {
            func number(_ key: String, _ fallback: CGFloat? = nil) throws -> CGFloat {
                if let text = a["android:" + key], let value = Double(text.replacingOccurrences(of: "dp", with: "")), value.isFinite {
                    return CGFloat(value)
                }
                if let fallback { return fallback }
                throw BrandError("missing brand source dimension")
            }
            switch name {
            case "vector": viewport = CGSize(width: try number("viewportWidth"), height: try number("viewportHeight"))
            case "group":
                let supported = Set(["android:translateX", "android:translateY", "android:scaleX", "android:scaleY"])
                try require(Set(a.keys).isSubset(of: supported), "unsupported vector transform")
                let local = CGAffineTransform(a: try number("scaleX", 1), b: 0, c: 0,
                    d: try number("scaleY", 1), tx: try number("translateX", 0), ty: try number("translateY", 0))
                // CGAffineTransform uses row-vector composition: local then parent.
                transforms.append(local.concatenating(transforms.last!))
            case "path":
                try require(Set(a.keys).isSubset(of: ["android:pathData", "android:fillColor"]), "unsupported vector path attributes")
                guard let source = a["android:pathData"], let fill = a["android:fillColor"] else {
                    throw BrandError("incomplete vector path")
                }
                var vector = try VectorPath(source), transform = transforms.last!
                guard let path = try vector.make().copy(using: &transform) else { throw BrandError("cannot transform source path") }
                shapes.append(Shape(path: path, fill: try color(fill), plate: transforms.count == 1))
            case "gradient":
                try require(a["android:angle"] == "0", "expected horizontal brand gradient")
                gradient = try [color(a["android:startColor"] ?? ""), color(a["android:endColor"] ?? "")]
            case "item":
                if a["android:drawable"] == "@drawable/icon" { bannerIconHeight = try number("height") }
                else if a["android:height"] != nil { bannerHeight = try number("height") }
            case "layer-list", "shape": break
            default: throw BrandError("unsupported brand XML element")
            }
        } catch { failure = error; parser.abortParsing() }
    }

    func parser(_ parser: XMLParser, didEndElement name: String, namespaceURI: String?, qualifiedName: String?) {
        if name == "group" { transforms.removeLast() }
    }
}

func writeJSON(_ value: [String: Any], _ directory: URL) throws {
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    try JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
        .write(to: directory.appendingPathComponent("Contents.json"))
}

enum Layer: String, CaseIterable { case foreground = "Foreground", plate = "Plate", background = "Background" }

func render(_ art: Artwork, width: Int, height: Int, layer: Layer?, output: URL) throws {
    let space = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width * 4, space: space, bitmapInfo: (width == height ? CGImageAlphaInfo.noneSkipLast : .premultipliedLast).rawValue) else {
        throw BrandError("cannot allocate brand bitmap")
    }
    context.clear(CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height)))
    context.translateBy(x: 0, y: CGFloat(height)); context.scaleBy(x: 1, y: -1)
    let square = width == height && layer == nil
    guard let plate = art.shapes.first(where: { $0.plate }) else {
        throw BrandError("missing icon background")
    }
    if square {
        context.setFillColor(plate.fill)
        context.fill(CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height)))
    } else if layer == nil || layer == .background {
        guard let gradient = CGGradient(colorsSpace: space, colors: art.gradient as CFArray, locations: [0, 1]) else {
            throw BrandError("cannot create brand gradient")
        }
        context.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: CGFloat(width), y: 0), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    }
    if layer != .background {
        let frame = square ? plate.path.boundingBoxOfPath : CGRect(origin: .zero, size: art.viewport)
        let ratio: CGFloat = square ? 1 : (layer == nil ? art.bannerIconHeight / art.bannerHeight : 0.94)
        let side = CGFloat(height) * ratio
        context.translateBy(x: (CGFloat(width) - side) / 2, y: (CGFloat(height) - side) / 2)
        context.scaleBy(x: side / frame.width, y: side / frame.height)
        context.translateBy(x: -frame.minX, y: -frame.minY)
        for shape in art.shapes {
            if square && shape.plate { continue }
            if let layer, (layer == .plate) != shape.plate { continue }
            context.setFillColor(shape.fill); context.addPath(shape.path); context.fillPath()
        }
    }
    guard let image = context.makeImage(),
          let destination = CGImageDestinationCreateWithURL(output as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        throw BrandError("cannot encode brand PNG")
    }
    CGImageDestinationAddImage(destination, image, nil)
    try require(CGImageDestinationFinalize(destination), "cannot finish brand PNG")
}

func generate(_ args: [String]) throws {
    let root = URL(fileURLWithPath: args[0], isDirectory: true), art = Artwork()
    let source = URL(fileURLWithPath: args[1], isDirectory: true)
    for file in ["icon.xml", "mark.xml", "banner.xml"] {
        try art.read(source.appendingPathComponent(file).path)
    }
    try require(art.viewport.width > 0 && art.viewport.height > 0 && art.shapes.count >= 2 &&
        art.shapes.contains(where: { $0.plate }) && art.gradient.count == 2 &&
        art.bannerHeight > 0 && art.bannerIconHeight > 0, "brand source is incomplete")
    let info: [String: Any] = ["author": args[2], "version": 1]
    try writeJSON(["info": info], root)
    if args[3] == "ios" {
        let icon = root.appendingPathComponent("AppIcon.appiconset")
        let images = [["idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "icon.png"]]
        try writeJSON(["info": info, "images": images], icon)
        try render(art, width: 1024, height: 1024, layer: nil, output: icon.appendingPathComponent("icon.png"))
        return
    }
    let brand = root.appendingPathComponent("App Icon & Top Shelf Image.brandassets")
    var assets: [[String: Any]] = []
    for (name, width, height, scales) in [("App Icon - Small", 400, 240, [1, 2]), ("App Icon - Large", 1280, 768, [1])] {
        let filename = name + ".imagestack", stack = brand.appendingPathComponent(filename)
        assets.append(["idiom": "tv", "filename": filename, "role": "primary-app-icon", "size": "\(width)x\(height)"])
        try writeJSON(["info": info, "layers": Layer.allCases.map { ["filename": $0.rawValue + ".imagestacklayer"] }], stack)
        for layer in Layer.allCases {
            let directory = stack.appendingPathComponent(layer.rawValue + ".imagestacklayer")
            try writeJSON(["info": info], directory)
            let images = directory.appendingPathComponent("Content.imageset")
            try writeJSON(["info": info, "images": scales.map { ["idiom": "tv", "scale": "\($0)x", "filename": "image@\($0)x.png"] }], images)
            for scale in scales {
                try autoreleasepool { try render(art, width: width * scale, height: height * scale, layer: layer,
                    output: images.appendingPathComponent("image@\(scale)x.png")) }
            }
        }
    }
    for (name, width, role) in [("Top Shelf Image", 1920, "top-shelf-image"), ("Top Shelf Image Wide", 2320, "top-shelf-image-wide")] {
        let filename = name + ".imageset", images = brand.appendingPathComponent(filename)
        assets.append(["idiom": "tv", "filename": filename, "role": role, "size": "\(width)x720"])
        try writeJSON(["info": info, "images": [1, 2].map { ["idiom": "tv", "scale": "\($0)x", "filename": "image@\($0)x.png"] }], images)
        for scale in [1, 2] {
            try autoreleasepool { try render(art, width: width * scale, height: 720 * scale, layer: nil,
                output: images.appendingPathComponent("image@\(scale)x.png")) }
        }
    }
    try writeJSON(["info": info, "assets": assets], brand)
}

func merge(_ args: [String]) throws {
    func plist(_ path: String) throws -> [String: Any] {
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        guard let value = try PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any] else {
            throw BrandError("invalid bundle metadata")
        }
        return value
    }
    var original = try plist(args[0])
    let generated = try plist(args[1])
    try require(generated["CFBundleIcons"] != nil, "actool did not emit app icon metadata")
    func combine(_ old: [String: Any], _ new: [String: Any]) -> [String: Any] {
        old.merging(new) { first, second in
            if let a = first as? [String: Any], let b = second as? [String: Any] { return combine(a, b) }
            return second
        }
    }
    original = combine(original, generated)
    try PropertyListSerialization.data(fromPropertyList: original, format: .xml, options: 0)
        .write(to: URL(fileURLWithPath: args[2]))
}

do {
    let args = Array(CommandLine.arguments.dropFirst())
    if args.first == "generate" && args.count == 5 { try generate(Array(args.dropFirst())) }
    else if args.first == "merge" && args.count == 4 { try merge(Array(args.dropFirst())) }
    else { throw BrandError("expected generate <catalog> <drawable-dir> <bundle-id> <platform> or merge <original> <partial> <output>") }
} catch {
    FileHandle.standardError.write(Data("brand generation failed: \(error)\n".utf8))
    exit(1)
}
