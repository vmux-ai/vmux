import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit

struct TargetWindow {
    let id: CGWindowID
    let pid: pid_t
    let level: Int
    let bounds: CGRect
}

final class BackdropPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

final class BackdropView: NSView {
    let theme: String
    let wallpaper: NSImage?

    init(frame: NSRect, theme: String, wallpaper: NSImage?) {
        self.theme = theme
        self.wallpaper = wallpaper
        super.init(frame: frame)
    }

    required init?(coder: NSCoder) {
        return nil
    }

    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        if let image = wallpaper {
            let size = image.size
            if size.width > 0 && size.height > 0 {
                let scale = max(bounds.width / size.width, bounds.height / size.height)
                let drawWidth = size.width * scale
                let drawHeight = size.height * scale
                let rect = NSRect(
                    x: (bounds.width - drawWidth) / 2.0,
                    y: (bounds.height - drawHeight) / 2.0,
                    width: drawWidth,
                    height: drawHeight
                )
                NSGraphicsContext.current?.imageInterpolation = .high
                image.draw(in: rect, from: .zero, operation: .copy, fraction: 1.0)
                return
            }
        }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let width = bounds.width
        let height = bounds.height
        let radiusBase = max(width, height)
        if theme == "light" {
            drawLinear(
                ctx, colorSpace: colorSpace,
                colors: [
                    CGColor(colorSpace: colorSpace, components: [0.933, 0.949, 0.973, 1.0])!,
                    CGColor(colorSpace: colorSpace, components: [0.910, 0.933, 0.969, 1.0])!,
                    CGColor(colorSpace: colorSpace, components: [0.886, 0.910, 0.957, 1.0])!,
                ],
                locations: [0.0, 0.5, 1.0],
                start: CGPoint(x: 0, y: height),
                end: CGPoint(x: width, y: 0)
            )
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.376, 0.647, 0.980, 0.18], center: CGPoint(x: width * 0.22, y: height * 0.76), radius: radiusBase * 0.56)
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.996, 0.953, 0.780, 0.34], center: CGPoint(x: width * 0.80, y: height * 0.28), radius: radiusBase * 0.54)
        } else {
            drawLinear(
                ctx, colorSpace: colorSpace,
                colors: [
                    CGColor(colorSpace: colorSpace, components: [0.031, 0.035, 0.059, 1.0])!,
                    CGColor(colorSpace: colorSpace, components: [0.047, 0.063, 0.125, 1.0])!,
                    CGColor(colorSpace: colorSpace, components: [0.067, 0.086, 0.165, 1.0])!,
                ],
                locations: [0.0, 0.52, 1.0],
                start: CGPoint(x: 0, y: height),
                end: CGPoint(x: width, y: 0)
            )
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.231, 0.510, 0.965, 0.28], center: CGPoint(x: width * 0.24, y: height * 0.72), radius: radiusBase * 0.58)
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.580, 0.639, 0.722, 0.12], center: CGPoint(x: width * 0.52, y: height * 0.86), radius: radiusBase * 0.42)
        }
    }

    private func drawLinear(_ ctx: CGContext, colorSpace: CGColorSpace, colors: [CGColor], locations: [CGFloat], start: CGPoint, end: CGPoint) {
        if let gradient = CGGradient(colorsSpace: colorSpace, colors: colors as CFArray, locations: locations) {
            ctx.drawLinearGradient(gradient, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        }
    }

    private func drawRadial(_ ctx: CGContext, colorSpace: CGColorSpace, rgba: [CGFloat], center: CGPoint, radius: CGFloat) {
        let startColor = CGColor(colorSpace: colorSpace, components: rgba)!
        let endColor = CGColor(colorSpace: colorSpace, components: [rgba[0], rgba[1], rgba[2], 0.0])!
        if let gradient = CGGradient(colorsSpace: colorSpace, colors: [startColor, endColor] as CFArray, locations: [0.0, 1.0]) {
            ctx.drawRadialGradient(gradient, startCenter: center, startRadius: 0, endCenter: center, endRadius: radius, options: [.drawsAfterEndLocation])
        }
    }
}

final class AsyncBox<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var result: Result<T, Error>?

    func finish(_ value: Result<T, Error>) {
        lock.lock()
        result = value
        lock.unlock()
    }

    func value() -> Result<T, Error>? {
        lock.lock()
        defer { lock.unlock() }
        return result
    }
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func loadImageFromPath(_ path: String) -> NSImage? {
    guard !path.isEmpty, FileManager.default.fileExists(atPath: path) else { return nil }
    guard let image = NSImage(contentsOfFile: path) else { return nil }
    return (image.size.width > 0 && image.size.height > 0) ? image : nil
}

func resolveOsWallpaper(for screen: NSScreen) -> NSImage? {
    if let url = NSWorkspace.shared.desktopImageURL(for: screen),
       let image = loadImageFromPath(url.path) {
        return image
    }
    let fallbacks = [
        "/System/Library/CoreServices/DefaultDesktop.heic",
        "/System/Library/Desktop Pictures/Sonoma.heic",
        "/System/Library/Desktop Pictures/Mac Blue.heic",
        "/System/Library/Desktop Pictures/Radial Sky Blue.heic",
    ]
    for path in fallbacks {
        if let image = loadImageFromPath(path) {
            return image
        }
    }
    return nil
}

func findTargetWindow(query: String, targetPid: pid_t?) -> TargetWindow? {
    let myPid = ProcessInfo.processInfo.processIdentifier
    let needle = query.lowercased()
    let lists: [CGWindowListOption] = [
        [.optionOnScreenOnly, .excludeDesktopElements],
        [.excludeDesktopElements],
    ]
    for option in lists {
        guard let infoList = CGWindowListCopyWindowInfo(option, kCGNullWindowID) as? [[String: Any]] else {
            continue
        }
        var best: TargetWindow?
        var bestScore: Double = -1
        for entry in infoList {
            let pid = (entry[kCGWindowOwnerPID as String] as? Int32) ?? 0
            if pid == myPid { continue }
            if let wanted = targetPid, pid != wanted { continue }
            let layer = (entry[kCGWindowLayer as String] as? Int) ?? -999
            if layer > 0 || layer < -5 { continue }
            let alpha = (entry[kCGWindowAlpha as String] as? Double) ?? 1.0
            if alpha <= 0.0 { continue }
            if targetPid == nil {
                let owner = (entry[kCGWindowOwnerName as String] as? String) ?? ""
                let ownerLower = owner.lowercased()
                let matched: Bool
                if needle == "vmux" {
                    matched = ownerLower == "vmux" || ownerLower == "vmux_desktop" || ownerLower.contains("vmux")
                } else {
                    matched = ownerLower.contains(needle)
                }
                if !matched { continue }
            }
            guard let id = entry[kCGWindowNumber as String] as? CGWindowID,
                  let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: boundsDict),
                  bounds.width >= 300,
                  bounds.height >= 300 else {
                continue
            }
            let title = (entry[kCGWindowName as String] as? String) ?? ""
            let isOnscreen = ((entry[kCGWindowIsOnscreen as String] as? NSNumber)?.boolValue) ?? false
            let score = Double(bounds.width * bounds.height)
                + (isOnscreen ? 1_000_000_000.0 : 0.0)
                + (!title.isEmpty ? 100_000_000.0 : 0.0)
            if score > bestScore {
                bestScore = score
                best = TargetWindow(id: id, pid: pid, level: layer, bounds: bounds)
            }
        }
        if let found = best {
            return found
        }
    }
    return nil
}

func screenForRect(_ cgRect: CGRect, primaryHeight: CGFloat) -> (NSScreen, CGRect, CGDirectDisplayID) {
    var chosen = NSScreen.screens.first!
    var chosenCG = CGRect(
        x: chosen.frame.origin.x,
        y: primaryHeight - chosen.frame.origin.y - chosen.frame.height,
        width: chosen.frame.width,
        height: chosen.frame.height
    )
    var bestArea: CGFloat = -1
    for screen in NSScreen.screens {
        let frame = screen.frame
        let screenCG = CGRect(
            x: frame.origin.x,
            y: primaryHeight - frame.origin.y - frame.height,
            width: frame.width,
            height: frame.height
        )
        let overlap = screenCG.intersection(cgRect)
        let area = overlap.isNull ? 0 : overlap.width * overlap.height
        if area > bestArea {
            bestArea = area
            chosen = screen
            chosenCG = screenCG
        }
    }
    let displayID = (chosen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? CGMainDisplayID()
    return (chosen, chosenCG, displayID)
}

func clampFrame(_ window: CGRect, to display: CGRect, padding: CGFloat) -> CGRect {
    let left = min(max(window.minX - padding, display.minX), display.maxX).rounded(.down)
    let top = min(max(window.minY - padding, display.minY), display.maxY).rounded(.down)
    let right = max(min(window.maxX + padding, display.maxX), left).rounded(.up)
    let bottom = max(min(window.maxY + padding, display.maxY), top).rounded(.up)
    return CGRect(x: left, y: top, width: right - left, height: bottom - top)
}

func matchesTargetFrame(_ lhs: CGRect, _ rhs: CGRect) -> Bool {
    abs(lhs.origin.x - rhs.origin.x) <= 2.0
        && abs(lhs.origin.y - rhs.origin.y) <= 2.0
        && abs(lhs.width - rhs.width) <= 2.0
        && abs(lhs.height - rhs.height) <= 2.0
}

@available(macOS 14.0, *)
func belongsToTarget(_ window: SCWindow, target: TargetWindow) -> Bool {
    if window.windowID == target.id {
        return true
    }
    guard window.owningApplication?.processID == target.pid else {
        return false
    }
    let title = window.title ?? ""
    return title.isEmpty && matchesTargetFrame(window.frame, target.bounds)
}

@available(macOS 14.0, *)
func captureWithScreenCaptureKit(
    displayID: CGDirectDisplayID,
    target: TargetWindow,
    backdropWindowID: CGWindowID,
    captureRectCG: CGRect,
    scale: CGFloat
) async throws -> CGImage {
    var content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
    var vmuxWindows = content.windows.filter { belongsToTarget($0, target: target) }
    var backdropWindow = content.windows.first(where: { $0.windowID == backdropWindowID })
    if !vmuxWindows.contains(where: { $0.windowID == target.id }) || backdropWindow == nil {
        content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        vmuxWindows = content.windows.filter { belongsToTarget($0, target: target) }
        backdropWindow = content.windows.first(where: { $0.windowID == backdropWindowID })
    }
    guard vmuxWindows.contains(where: { $0.windowID == target.id }), let backdrop = backdropWindow else {
        throw NSError(domain: "VmuxScreenshot", code: 2, userInfo: [
            NSLocalizedDescriptionKey: "ScreenCaptureKit could not locate both Vmux and backdrop windows. Verify Screen Recording permission in System Settings > Privacy & Security > Screen & System Audio Recording."
        ])
    }
    guard let display = content.displays.first(where: { $0.displayID == displayID }) ?? content.displays.first else {
        throw NSError(domain: "VmuxScreenshot", code: 3, userInfo: [
            NSLocalizedDescriptionKey: "ScreenCaptureKit could not resolve the target display."
        ])
    }
    var included: [SCWindow] = [backdrop]
    included.append(contentsOf: vmuxWindows)
    let filter = SCContentFilter(display: display, including: included)
    let config = SCStreamConfiguration()
    config.sourceRect = CGRect(
        x: captureRectCG.origin.x - display.frame.origin.x,
        y: captureRectCG.origin.y - display.frame.origin.y,
        width: captureRectCG.width,
        height: captureRectCG.height
    )
    config.width = max(1, Int((captureRectCG.width * scale).rounded()))
    config.height = max(1, Int((captureRectCG.height * scale).rounded()))
    config.showsCursor = false
    config.scalesToFit = false
    config.colorSpaceName = CGColorSpace.sRGB
    if #available(macOS 15.0, *) {
        config.captureResolution = .best
    }
    return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
}

func writeImage(_ image: CGImage, to path: String, format: String) throws {
    let rep = NSBitmapImageRep(cgImage: image)
    let data: Data?
    if format == "png" {
        data = rep.representation(using: .png, properties: [:])
    } else {
        data = rep.representation(using: .jpeg, properties: [.compressionFactor: NSNumber(value: 0.92)])
    }
    guard let encoded = data else {
        throw NSError(domain: "VmuxScreenshot", code: 4, userInfo: [
            NSLocalizedDescriptionKey: "Failed to encode screenshot as \(format)."
        ])
    }
    try encoded.write(to: URL(fileURLWithPath: path), options: .atomic)
}

func captureWithScreencaptureTool(rect: CGRect, format: String, outPath: String) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    let region = "\(Int(rect.origin.x)),\(Int(rect.origin.y)),\(Int(rect.width)),\(Int(rect.height))"
    process.arguments = ["-x", "-t", format, "-R", region, outPath]
    try process.run()
    process.waitUntilExit()
    if process.terminationStatus != 0 {
        throw NSError(domain: "VmuxScreenshot", code: Int(process.terminationStatus), userInfo: [
            NSLocalizedDescriptionKey: "screencapture exited with status \(process.terminationStatus). Verify Screen Recording permission."
        ])
    }
}

let args = CommandLine.arguments
guard args.count >= 10 else {
    fail("Internal screenshot helper requires 9 arguments")
}

let outPath = args[1]
let format = args[2]
let backdropKind = args[3]
let theme = args[4]
let padding = CGFloat(Double(args[5]) ?? 0.0)
let appQuery = args[6]
let settleMs = Double(args[7]) ?? 300.0
let wallpaperPath = args[8]
let targetPid: pid_t? = Int32(args[9])

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

if let session = CGSessionCopyCurrentDictionary() as? [String: Any],
   let locked = session["CGSSessionScreenIsLocked"] as? Bool,
   locked {
    fail("macOS screen is locked; unlock the display before capturing screenshots.")
}

guard let primaryScreen = NSScreen.screens.first else {
    fail("No displays available for screenshot capture")
}
let primaryHeight = primaryScreen.frame.height

guard let target = findTargetWindow(query: appQuery, targetPid: targetPid) else {
    if appQuery.lowercased() == "vmux" {
        fail("No visible Vmux window found. Launch Vmux first (e.g. vmux run main) and retry.")
    } else {
        fail("No visible window matching '\(appQuery)' found.")
    }
}

let (targetScreen, screenCG, displayID) = screenForRect(target.bounds, primaryHeight: primaryHeight)

var wallpaperImage: NSImage? = nil
if backdropKind == "custom" {
    guard let loaded = loadImageFromPath(wallpaperPath) else {
        fail("Failed to load wallpaper image at \(wallpaperPath)")
    }
    wallpaperImage = loaded
} else if backdropKind == "os" {
    wallpaperImage = resolveOsWallpaper(for: targetScreen)
}

let captureRectCG = clampFrame(target.bounds, to: screenCG, padding: padding)
guard captureRectCG.width >= 1 && captureRectCG.height >= 1 else {
    fail("Computed screenshot frame is empty")
}

let nsRect = NSRect(
    x: captureRectCG.origin.x,
    y: primaryHeight - captureRectCG.origin.y - captureRectCG.height,
    width: captureRectCG.width,
    height: captureRectCG.height
)

let panel = BackdropPanel(
    contentRect: nsRect,
    styleMask: [.borderless, .nonactivatingPanel],
    backing: .buffered,
    defer: false
)
panel.isOpaque = true
panel.hasShadow = false
panel.ignoresMouseEvents = true
panel.hidesOnDeactivate = false
panel.isReleasedWhenClosed = false
let normalLevel = Int(CGWindowLevelForKey(.normalWindow))
panel.level = NSWindow.Level(rawValue: min(target.level, normalLevel) - 1)
panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
panel.backgroundColor = .clear
panel.contentView = BackdropView(frame: NSRect(origin: .zero, size: nsRect.size), theme: theme, wallpaper: wallpaperImage)
panel.orderBack(nil)
panel.contentView?.displayIfNeeded()

RunLoop.current.run(until: Date().addingTimeInterval(max(0.05, settleMs / 1000.0)))

let outURL = URL(fileURLWithPath: outPath)
try FileManager.default.createDirectory(at: outURL.deletingLastPathComponent(), withIntermediateDirectories: true)

var captureError: Error? = nil
if #available(macOS 14.0, *) {
    let box = AsyncBox<CGImage>()
    let backdropID = CGWindowID(panel.windowNumber)
    let scale = targetScreen.backingScaleFactor
    let capturedTarget = target
    Task.detached(priority: .userInitiated) {
        do {
            let image = try await captureWithScreenCaptureKit(
                displayID: displayID,
                target: capturedTarget,
                backdropWindowID: backdropID,
                captureRectCG: captureRectCG,
                scale: scale
            )
            box.finish(.success(image))
        } catch {
            box.finish(.failure(error))
        }
    }
    let deadline = Date().addingTimeInterval(15.0)
    while box.value() == nil && Date() < deadline {
        RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01))
    }
    switch box.value() {
    case .some(.success(let image)):
        do {
            try writeImage(image, to: outPath, format: format)
        } catch {
            captureError = error
        }
    case .some(.failure(let error)):
        captureError = error
    case .none:
        captureError = NSError(domain: "VmuxScreenshot", code: 5, userInfo: [
            NSLocalizedDescriptionKey: "Timed out waiting for ScreenCaptureKit image capture."
        ])
    }
} else {
    do {
        try captureWithScreencaptureTool(rect: captureRectCG, format: format, outPath: outPath)
    } catch {
        captureError = error
    }
}

panel.orderOut(nil)
panel.close()

if let error = captureError {
    fail(error.localizedDescription)
}

print("FRAME \(Int(captureRectCG.origin.x)) \(Int(captureRectCG.origin.y)) \(Int(captureRectCG.width)) \(Int(captureRectCG.height))")
