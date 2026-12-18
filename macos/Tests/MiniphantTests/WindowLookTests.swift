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
    let probe = WindowLook.Probe()
    probe.background = .white
    first.contentView!.addSubview(probe)
    #expect(first.backgroundColor == NSColor(Color.white))
    let initial = first.paints
    probe.background = .white
    #expect(first.paints == initial)

    probe.background = .black
    #expect(first.backgroundColor == NSColor(Color.black))
    second.contentView!.addSubview(probe)
    #expect(second.backgroundColor == NSColor(Color.black))
    #expect(
        second.titleVisibility == .hidden && second.titlebarAppearsTransparent && second.isOpaque)
}
