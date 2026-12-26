import AppKit
import SwiftUI
import Testing

@testable import Miniphant

@MainActor
private final class Window: NSWindow {
    var paints = 0
    override var backgroundColor: NSColor! {
        didSet { paints += 1 }
    }
}

@MainActor
@Test func windowLookChangesOnlyWithTheThemeOrWindow() {
    _ = NSApplication.shared
    func window() -> Window {
        Window(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false)
    }
    let first = window()
    let second = window()
    func look(_ background: Color, opacity: Double = 1) -> WindowLook {
        WindowLook(background: background, dark: false, ground: .init(opacity: opacity))
    }
    let probe = WindowLook.Probe()
    probe.look = look(.white)
    first.contentView!.addSubview(probe)
    #expect(first.backgroundColor == NSColor(Color.white) && first.isOpaque)
    let initial = first.paints
    probe.look = look(.white)
    #expect(first.paints == initial)

    // As much of the desktop shows through as in the user's terminal.
    probe.look = look(.black, opacity: 0.7)
    #expect(first.backgroundColor.alphaComponent == 0.7 && !first.isOpaque)
    second.contentView!.addSubview(probe)
    #expect(second.backgroundColor.alphaComponent == 0.7)
    #expect(second.titleVisibility == .hidden && second.titlebarAppearsTransparent)
}
