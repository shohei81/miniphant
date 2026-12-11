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

    /// Asked to act on the panes by a key bound in the engine's own
    /// configuration; returns whether anything came of it.
    var onPaneCommand: ((PaneCommand) -> Bool)? {
        get { surface.onPaneCommand }
        set { surface.onPaneCommand = newValue }
    }

    /// How much of its brightness a terminal keeps while its pane is not
    /// focused, as the engine's `unfocused-split-opacity` says.
    static var unfocusedOpacity: Double {
        GhosttyRuntime.shared?.unfocusedSplitOpacity ?? 0.7
    }

    /// What a terminal is dimmed towards while its pane is not focused: the
    /// engine's `unfocused-split-fill`, else the terminal's background.
    static var unfocusedFill: Color? {
        GhosttyRuntime.shared.map { runtime in
            let fill = runtime.unfocusedSplitFill
            return Color(.sRGB, red: fill.red, green: fill.green, blue: fill.blue)
        }
    }

    /// What the engine's search of the terminal has found so far.
    var search: TerminalSearch { surface.search }

    /// Searches the terminal's text, scrollback included, for `needle`. The
    /// engine marks what it finds in its own way, shows the newest match,
    /// and reports to `search`. An empty needle finds nothing.
    func find(_ needle: String) {
        surface.bindingAction("search:\(needle)")
    }

    /// Goes on to the match before the one shown, towards older text.
    func findNext() {
        surface.bindingAction("navigate_search:next")
    }

    func findPrevious() {
        surface.bindingAction("navigate_search:previous")
    }

    /// Ends the search and takes its marks off the terminal.
    func endFind() {
        surface.bindingAction("end_search")
        search.reset()
    }

    /// Ends the command's process and stops rendering.
    func close() {
        surface.close()
    }
}

/// A search of a terminal's text as far as the engine has got with it, and
/// what the terminal asks of the search field through keys the user bound
/// in the engine's own configuration.
@MainActor
@Observable
final class TerminalSearch {
    /// How many places the words stand in; `nil` until they are counted.
    private(set) var total: Int?
    /// The match the terminal shows, counted from 0 at the newest.
    private(set) var selected: Int?
    /// Bumped when the terminal asks for the search field.
    private(set) var requests = 0
    /// The words the terminal asks to search for, if it named any.
    private(set) var requested = ""
    /// Bumped when the terminal ended the search itself.
    private(set) var ends = 0

    func found(total: Int?) {
        self.total = total
    }

    func showing(_ selected: Int?) {
        self.selected = selected
    }

    func asked(for needle: String) {
        requested = needle
        requests += 1
    }

    func ended() {
        reset()
        ends += 1
    }

    func reset() {
        total = nil
        selected = nil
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
