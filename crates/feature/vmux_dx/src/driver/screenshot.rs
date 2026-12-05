#[cfg(target_os = "macos")]
use std::fs;
#[cfg(target_os = "macos")]
use std::process::Command;

use crate::Result;
#[cfg(target_os = "macos")]
use crate::execution::Execution;
use crate::screenshot::{CaptureFrame, ScreenshotRequest};
#[cfg(target_os = "macos")]
use crate::temporary::Temporary;

#[cfg(target_os = "macos")]
const CAPTURE_SCRIPT: &str = r#"import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit

struct TargetWindow {
    let id: CGWindowID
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
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.647, 0.706, 0.988, 0.14], center: CGPoint(x: width * 0.56, y: height * 0.84), radius: radiusBase * 0.44)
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
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.545, 0.361, 0.965, 0.18], center: CGPoint(x: width * 0.78, y: height * 0.30), radius: radiusBase * 0.54)
            drawRadial(ctx, colorSpace: colorSpace, rgba: [0.580, 0.639, 0.722, 0.10], center: CGPoint(x: width * 0.52, y: height * 0.86), radius: radiusBase * 0.42)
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

func findTargetWindow(query: String) -> TargetWindow? {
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
        var bestArea: CGFloat = 0
        for entry in infoList {
            let pid = (entry[kCGWindowOwnerPID as String] as? Int32) ?? 0
            if pid == myPid { continue }
            let layer = (entry[kCGWindowLayer as String] as? Int) ?? -1
            if layer != 0 { continue }
            let alpha = (entry[kCGWindowAlpha as String] as? Double) ?? 1.0
            if alpha <= 0.0 { continue }
            let owner = (entry[kCGWindowOwnerName as String] as? String) ?? ""
            let ownerLower = owner.lowercased()
            let matched: Bool
            if needle == "vmux" {
                matched = ownerLower == "vmux" || ownerLower == "vmux_desktop" || ownerLower.contains("vmux")
            } else {
                matched = ownerLower.contains(needle)
            }
            if !matched { continue }
            guard let id = entry[kCGWindowNumber as String] as? CGWindowID,
                  let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: boundsDict),
                  bounds.width >= 200,
                  bounds.height >= 200 else {
                continue
            }
            let area = bounds.width * bounds.height
            if area > bestArea {
                bestArea = area
                best = TargetWindow(id: id, bounds: bounds)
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

@available(macOS 14.0, *)
func captureWithScreenCaptureKit(
    displayID: CGDirectDisplayID,
    targetWindowID: CGWindowID,
    backdropWindowID: CGWindowID,
    captureRectCG: CGRect,
    scale: CGFloat
) async throws -> CGImage {
    var content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
    var vmuxWindow = content.windows.first(where: { $0.windowID == targetWindowID })
    var backdropWindow = content.windows.first(where: { $0.windowID == backdropWindowID })
    if vmuxWindow == nil || backdropWindow == nil {
        content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        vmuxWindow = content.windows.first(where: { $0.windowID == targetWindowID })
        backdropWindow = content.windows.first(where: { $0.windowID == backdropWindowID })
    }
    guard let vmux = vmuxWindow, let backdrop = backdropWindow else {
        throw NSError(domain: "VmuxScreenshot", code: 2, userInfo: [
            NSLocalizedDescriptionKey: "ScreenCaptureKit could not locate both Vmux and backdrop windows. Verify Screen Recording permission in System Settings > Privacy & Security > Screen & System Audio Recording."
        ])
    }
    guard let display = content.displays.first(where: { $0.displayID == displayID }) ?? content.displays.first else {
        throw NSError(domain: "VmuxScreenshot", code: 3, userInfo: [
            NSLocalizedDescriptionKey: "ScreenCaptureKit could not resolve the target display."
        ])
    }
    let filter = SCContentFilter(display: display, including: [backdrop, vmux])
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
guard args.count >= 8 else {
    fail("Internal screenshot helper requires 7 arguments")
}

let outPath = args[1]
let format = args[2]
let theme = args[3]
let padding = CGFloat(Double(args[4]) ?? 72.0)
let appQuery = args[5]
let settleMs = Double(args[6]) ?? 300.0
let wallpaperPath = args[7]

var wallpaperImage: NSImage? = nil
if !wallpaperPath.isEmpty {
    guard let loaded = NSImage(contentsOfFile: wallpaperPath) else {
        fail("Failed to load wallpaper image at \(wallpaperPath)")
    }
    wallpaperImage = loaded
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

guard let primaryScreen = NSScreen.screens.first else {
    fail("No displays available for screenshot capture")
}
let primaryHeight = primaryScreen.frame.height

guard let target = findTargetWindow(query: appQuery) else {
    if appQuery.lowercased() == "vmux" {
        fail("No visible Vmux window found. Launch Vmux first (e.g. vmux run main) and retry.")
    } else {
        fail("No visible window matching '\(appQuery)' found.")
    }
}

let (targetScreen, screenCG, displayID) = screenForRect(target.bounds, primaryHeight: primaryHeight)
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
panel.level = .normal
panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
panel.backgroundColor = .clear
panel.contentView = BackdropView(frame: NSRect(origin: .zero, size: nsRect.size), theme: theme, wallpaper: wallpaperImage)
panel.order(.below, relativeTo: Int(target.id))
panel.contentView?.displayIfNeeded()

RunLoop.current.run(until: Date().addingTimeInterval(max(0.05, settleMs / 1000.0)))

let outURL = URL(fileURLWithPath: outPath)
try FileManager.default.createDirectory(at: outURL.deletingLastPathComponent(), withIntermediateDirectories: true)

var captureError: Error? = nil
if #available(macOS 14.0, *) {
    let box = AsyncBox<CGImage>()
    let backdropID = CGWindowID(panel.windowNumber)
    let scale = targetScreen.backingScaleFactor
    let targetID = target.id
    Task.detached(priority: .userInitiated) {
        do {
            let image = try await captureWithScreenCaptureKit(
                displayID: displayID,
                targetWindowID: targetID,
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
"#;

pub(crate) struct StudioScreenshotDriver;

impl StudioScreenshotDriver {
    #[cfg(target_os = "macos")]
    pub(crate) fn capture(request: &ScreenshotRequest) -> Result<CaptureFrame> {
        if let Some(wallpaper) = &request.wallpaper
            && !wallpaper.is_file()
        {
            return Err(format!("Wallpaper file not found: {}", wallpaper.display()).into());
        }
        if let Some(parent) = request.output.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let temp = Temporary::create(&std::env::temp_dir(), "vmux-dx-screenshot")?;
        let script_path = temp.path().join("capture.swift");
        fs::write(&script_path, CAPTURE_SCRIPT)?;
        let wallpaper_arg = request
            .wallpaper
            .as_ref()
            .map(|path| path.as_os_str().to_os_string())
            .unwrap_or_default();
        let mut command = Command::new("/usr/bin/swift");
        command
            .arg(&script_path)
            .arg(&request.output)
            .arg(request.format.as_str())
            .arg(request.theme.as_str())
            .arg(request.padding.to_string())
            .arg(&request.app)
            .arg(request.settle_ms.to_string())
            .arg(wallpaper_arg);
        let output = Execution::new(command).output_any(None)?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.is_empty() {
                return Err(format!(
                    "Studio screenshot capture failed with exit status {}",
                    output.status
                )
                .into());
            }
            return Err(stderr.into());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let frame_line = stdout
            .lines()
            .rev()
            .find(|line| line.starts_with("FRAME "))
            .ok_or("Studio screenshot helper did not report capture geometry")?;
        CaptureFrame::parse_line(frame_line)
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn capture(_request: &ScreenshotRequest) -> Result<CaptureFrame> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}
