import AppKit
import MphantFFI
import SwiftUI

/// The Sessions tab as the user split it: panes side by side and one above
/// the other, each showing a session of any paired machine, with a 1 px
/// line between them that a drag moves. The panes that are not focused are
/// dimmed as the terminal configuration's `unfocused-split-opacity` says.
///
/// Every pane is laid out from the same list, by its id, so splitting or
/// closing one leaves the others, and their terminals, as they are.
struct SessionPanesView: View {
    let model: AppModel

    var body: some View {
        GeometryReader { geometry in
            let size = geometry.size
            let frames = model.panes.frames(in: size, divider: Size.line)
            let several = model.panes.count > 1
            ZStack(alignment: .topLeading) {
                ForEach(model.panes.panes) { pane in
                    let frame = frames.panes[pane.id] ?? .zero
                    let focused = pane.id == model.panes.focused
                    SessionPane(model: model, pane: pane)
                        .environment(
                            \.pane,
                            PaneContext(
                                id: pane.id, focused: focused,
                                underWindowButtons: frame.minX == 0 && frame.minY == 0,
                                dimmed: several && !focused)
                        )
                        .accessibilityElement(children: .contain)
                        .accessibilityLabel(several ? "Pane" : "")
                        .frame(width: frame.width, height: frame.height)
                        .position(x: frame.midX, y: frame.midY)
                }
                ForEach(frames.dividers) { divider in
                    PaneDivider(model: model, divider: divider)
                }
            }
            .coordinateSpace(.named(PaneDivider.space))
            .background(PaneEvents(model: model))
            .onChange(of: size, initial: true) { model.paneArea = size }
        }
    }
}

/// What one pane shows: its session, or why there is none.
private struct SessionPane: View {
    let model: AppModel
    let pane: PaneLayout.Pane

    var body: some View {
        if let ref = pane.session, let machine = model.machine(id: ref.machine),
            !machine.isStopped, let session = machine.session(id: ref.session)
        {
            // It dims its parts itself: a terminal towards its own background.
            SessionContentView(model: model, machine: machine, session: session)
                // A fresh view per session, so each gets its own terminal.
                .id(ref)
        } else {
            placeholder
                .dimmedUnlessFocused()
        }
    }

    @ViewBuilder
    private var placeholder: some View {
        if let ref = pane.session, let machine = model.machine(id: ref.machine) {
            if machine.isStopped {
                StoppedMachineView(model: model, machine: machine)
            } else if !machine.herdrOnline {
                EmptyNote("herdr is not running on “\(machine.name)”")
            } else if machine.state == .connected {
                EmptyNote("This session has ended")
            } else {
                ConnectingView(machine: machine)
            }
        } else if model.panes.count == 1 {
            NothingSelected(model: model, text: "No session selected")
        } else {
            EmptyNote("No session selected")
        }
    }
}

/// The line between the two sides of a split: 1 px to see, wider to grab.
/// A double click shares the space out evenly again.
private struct PaneDivider: View {
    static let space = "panes"

    let model: AppModel
    let divider: PaneLayout.Divider
    @Environment(\.theme) private var theme

    var body: some View {
        let sideBySide = divider.axis == .horizontal
        ZStack {
            Color.clear
                .contentShape(Rectangle())
            Rectangle()
                .fill(theme.line)
                .frame(width: sideBySide ? Size.line : nil, height: sideBySide ? nil : Size.line)
        }
        .frame(
            width: sideBySide ? Size.dividerGrip : divider.line.width,
            height: sideBySide ? divider.line.height : Size.dividerGrip
        )
        .position(x: divider.line.midX, y: divider.line.midY)
        .onHover { inside in
            if inside {
                (sideBySide ? NSCursor.resizeLeftRight : NSCursor.resizeUpDown).push()
            } else {
                NSCursor.pop()
            }
        }
        .gesture(
            DragGesture(coordinateSpace: .named(Self.space))
                .onChanged { drag in
                    let area = divider.area
                    let extent = sideBySide ? area.width : area.height
                    let at = sideBySide ? drag.location.x - area.minX : drag.location.y - area.minY
                    guard extent > Size.line else { return }
                    model.setRatio(at / (extent - Size.line), of: divider.id, extent: extent)
                }
                .onEnded { _ in model.paneResized() }
        )
        .onTapGesture(count: 2) { model.perform(.equalize) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(sideBySide ? "Line between panes side by side" : "Line between panes")
        .accessibilityValue("\(Int((divider.ratio * 100).rounded())) %")
        .accessibilityAdjustableAction { direction in
            let extent = sideBySide ? divider.area.width : divider.area.height
            let step = direction == .increment ? 0.05 : -0.05
            model.setRatio(divider.ratio + step, of: divider.id, extent: extent)
            model.paneResized()
        }
    }
}

/// Which pane a view is in, for what only the focused pane acts on.
struct PaneContext: Equatable {
    var id: UUID?
    var focused = true
    /// The pane reaches the window's top left corner, where the window's
    /// buttons sit while the sidebar is hidden.
    var underWindowButtons = true
    /// Other panes are on show and this one is not focused.
    var dimmed = false
}

private struct PaneContextKey: EnvironmentKey {
    static let defaultValue = PaneContext()
}

extension EnvironmentValues {
    var pane: PaneContext {
        get { self[PaneContextKey.self] }
        set { self[PaneContextKey.self] = newValue }
    }
}

extension View {
    /// Runs `action` when the keyboard is asked into the pane this view is
    /// in: by Focus prompt while the pane is focused, or by a pane command
    /// that focused it.
    func onKeyboardRequest(_ model: AppModel, perform action: @escaping () -> Void) -> some View {
        modifier(KeyboardRequest(model: model, action: action))
    }
}

extension View {
    /// Dims the view while its pane is not focused, as Ghostty dims its
    /// unfocused splits: towards `fill`, by default the background.
    func dimmedUnlessFocused(towards fill: Color? = nil) -> some View {
        modifier(Dimmed(fill: fill))
    }
}

private struct Dimmed: ViewModifier {
    let fill: Color?
    @Environment(\.pane) private var pane
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content.overlay {
            if pane.dimmed {
                (fill ?? theme.background)
                    .opacity(1 - EmbeddedTerminal.unfocusedOpacity)
                    .allowsHitTesting(false)
            }
        }
    }
}

private struct KeyboardRequest: ViewModifier {
    let model: AppModel
    let action: () -> Void
    @Environment(\.pane) private var pane

    func body(content: Content) -> some View {
        content
            .onChange(of: model.promptFocusRequests) {
                if pane.focused { action() }
            }
            .onChange(of: model.paneKeyboardRequest) { _, request in
                if request.pane == pane.id { action() }
            }
    }
}

/// Watches the window's clicks and keys for the panes: a click focuses the
/// pane it lands in, and a key of the terminal configuration that acts on
/// panes does so in every pane, not only in a terminal. Arrows and the keys
/// beside them stay with a text field that is being typed in.
private struct PaneEvents: NSViewRepresentable {
    let model: AppModel

    func makeNSView(context: Context) -> Probe {
        Probe(model: model)
    }

    func updateNSView(_ probe: Probe, context: Context) {
        probe.model = model
    }

    final class Probe: NSView {
        var model: AppModel
        private var monitor: Any?

        init(model: AppModel) {
            self.model = model
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) {
            fatalError("Probe is created in code")
        }

        // Top left, as SwiftUI lays out the panes.
        override var isFlipped: Bool { true }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown]) {
                [weak self] event in
                let consumed = MainActor.assumeIsolated { self?.consumes(event) ?? false }
                return consumed ? nil : event
            }
        }

        private func consumes(_ event: NSEvent) -> Bool {
            guard let window, event.window === window else { return false }
            switch event.type {
            case .leftMouseDown:
                let point = convert(event.locationInWindow, from: nil)
                let frames = model.panes.frames(in: bounds.size, divider: Size.line)
                if let pane = frames.panes.first(where: { $0.value.contains(point) })?.key,
                    pane != model.panes.focused
                {
                    // What the click lands on takes the keyboard, if anything;
                    // the pane that had it does not keep it.
                    window.makeFirstResponder(nil)
                    model.focusPane(pane)
                }
                return false
            case .keyDown:
                guard let key = PaneKey.command(for: event) else { return false }
                if key.movesThroughText, let text = window.firstResponder as? NSTextView,
                    text.isEditable
                {
                    return false
                }
                return model.perform(key.command)
            default:
                return false
            }
        }
    }
}
