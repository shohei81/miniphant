import AppKit
import SwiftUI

/// A terminal running one command inside the app. This type is the whole
/// seam to the terminal engine (libghostty): replacing the engine means
/// reimplementing it, and nothing outside this directory names the engine.
@MainActor
final class EmbeddedTerminal {
    let view: NSView
    private let surface: GhosttySurfaceView

    /// Starts `command` (a shell command line) in a new terminal, with
    /// `environment` added to the app's own, or returns `nil` if the engine
    /// cannot start. `onExit` runs once when the command's process ends.
    init?(command: String, environment: [String: String], onExit: @escaping () -> Void) {
        guard let runtime = GhosttyRuntime.shared else { return nil }
        surface = GhosttySurfaceView(runtime: runtime, command: command, environment: environment)
        surface.onExit = onExit
        view = surface
    }

    /// Gives the terminal keyboard focus.
    func focus() {
        surface.window?.makeFirstResponder(surface)
    }

    /// Ends the command's process and stops rendering.
    func close() {
        surface.close()
    }
}

/// Shows an `EmbeddedTerminal` in SwiftUI.
struct TerminalView: NSViewRepresentable {
    let terminal: EmbeddedTerminal

    func makeNSView(context: Context) -> NSView {
        let container = NSView()
        show(terminal, in: container)
        return container
    }

    func updateNSView(_ container: NSView, context: Context) {
        if container.subviews.first !== terminal.view {
            show(terminal, in: container)
        }
    }

    private func show(_ terminal: EmbeddedTerminal, in container: NSView) {
        container.subviews.forEach { $0.removeFromSuperview() }
        terminal.view.frame = container.bounds
        terminal.view.autoresizingMask = [.width, .height]
        container.addSubview(terminal.view)
    }
}
