import AppKit
import MphantFFI
import SwiftUI

/// The live terminal of a session in one window: a libghostty surface that
/// runs the app's own `mph attach --pipe`, whose bytes go over the app's
/// connection to the session's hub. It goes on while its window shows it, in
/// whichever tab; closing it leaves the session as it is.
@MainActor
@Observable
final class SessionTerminal {
    /// The size, who reads what is typed, and where an agent takes input, as
    /// the hub last said.
    private(set) var state: TerminalState?
    /// Another device gave the terminal its own size. It is shown at that
    /// size until `takeBack()`.
    private(set) var elsewhere = false
    /// Why the terminal cannot be shown, or that its session ended.
    private(set) var problem: String?
    private(set) var ended = false
    /// How the characters lie in the surface.
    private(set) var grid = GhosttySurfaceView.Grid()

    @ObservationIgnored let stage = TerminalStage()
    @ObservationIgnored private var surface: GhosttySurfaceView?
    @ObservationIgnored private var pipe: TerminalPipe?
    @ObservationIgnored private var check: Task<Void, Never>?
    /// The size of the terminal when this device decides it.
    @ObservationIgnored private var own: (columns: Int, rows: Int)?
    /// Its window shows the terminal, which has its size. Else it is behind a
    /// conversation, and that window's size is nothing to it.
    @ObservationIgnored private(set) var follows: Bool
    /// The size it was last found in, behind a conversation, that is too small
    /// for the agent.
    @ObservationIgnored private var tooSmall: ScreenSize?
    @ObservationIgnored private var starts: [Date] = []

    /// A device that only watches shows the terminal as it is and decides
    /// nothing.
    @ObservationIgnored private let control: Bool

    /// Runs when the hub said something new of the terminal.
    @ObservationIgnored var onState: ((TerminalState) -> Void)?
    /// Runs before a click reaches the program.
    @ObservationIgnored var onClick: (() -> Void)?
    /// A link in it was opened; without this the browser opens it.
    @ObservationIgnored var onLink: ((String) -> Void)?
    /// Runs when the size of a character is known or changed, with its font.
    @ObservationIgnored var onCell: ((CGSize, CTFont?) -> Void)?

    /// The size a character is known to have, before any was drawn.
    @ObservationIgnored private let cell: CGSize?

    /// `open` attaches to the session and hands out what `mph` connects to.
    init(
        control: Bool, cell: CGSize?, follows: Bool,
        open: (any TerminalPipeListener) throws -> TerminalPipe
    ) {
        self.control = control
        self.cell = cell
        self.follows = follows
        let listener = PipeEvents { [weak self] event in
            switch event {
            case .state(let state): self?.heard(state)
            case .detached(let reason): self?.detached(reason)
            }
        }
        do {
            pipe = try open(listener)
            start()
        } catch {
            problem = error.told
        }
    }

    /// Runs `mph` in a new surface, which draws the terminal from the start.
    private func start() {
        guard let pipe else { return }
        guard let runtime = GhosttyRuntime.shared, let programs = HubInstall.bundled else {
            problem = L10n.now.t(
                "Download Miniphant again to have terminals: this copy came without a part",
                "Miniphantをもう一度ダウンロードすると、ターミナルを使えます。このアプリは一部が欠けています")
            return
        }
        let attach =
            Self.quoted(programs.appending(path: "mph").path) + " attach --pipe "
            + Self.quoted(pipe.path())
        let surface = GhosttySurfaceView(runtime: runtime) { [cell] size in
            // A surface starts its command at a size of libghostty's own, and
            // gives it the real one only a moment later: the program behind it
            // would draw itself for both.
            let cell = cell ?? .zero
            guard cell.width > 0, cell.height > 0, size.width >= cell.width,
                size.height >= cell.height
            else { return attach }
            let (columns, rows) = (Int(size.width / cell.width), Int(size.height / cell.height))
            return "/bin/sh -c "
                + Self.quoted("stty columns \(columns) rows \(rows); exec \(attach)")
        }
        surface.onExit = { [weak self] in self?.exited() }
        surface.onGrid = { [weak self] in self?.gridChanged() }
        surface.onMouseDown = { [weak self] in
            self?.takeBack()
            self?.onClick?()
        }
        surface.onLink = { [weak self] link in
            if let onLink = self?.onLink { onLink(link) } else { WebLink.open(link) }
        }
        self.surface?.close()
        self.surface = surface
        starts.append(Date())
        if !follows { settleBehind() }
        stage.surface = surface
    }

    /// `mph` went away while the session goes on: another one shows it
    /// again, unless they keep going away.
    private func exited() {
        guard !ended, pipe != nil else { return }
        starts = starts.filter { $0.timeIntervalSinceNow > -10 }
        guard starts.count < 3 else {
            problem = L10n.now.t(
                "The terminal keeps closing. Open the session again to retry.",
                "ターミナルが繰り返し終了しています。セッションを開き直してください。")
            return
        }
        let held = stage.window?.firstResponder === surface
        start()
        if held { focus() }
    }

    private static func quoted(_ text: String) -> String {
        "'" + text.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    /// Ends the attachment and stops rendering.
    func close() {
        check?.cancel()
        surface?.close()
        surface = nil
        stage.surface = nil
        pipe = nil
        ended = true
    }

    // MARK: - Size

    private func heard(_ state: TerminalState) {
        if self.state != state { self.state = state }
        onState?(state)
        settleSize()
    }

    private func detached(_ reason: String?) {
        ended = true
        problem = reason
    }

    private func gridChanged() {
        guard let surface else { return }
        let cell = grid.cell
        grid = surface.grid
        if grid.cell != cell {
            onCell?(grid.cell, surface.font)
        }
        if !follows {
            settleBehind()
        } else if !elsewhere {
            own = (grid.columns, grid.rows)
            settleSize()
        }
    }

    /// Whether the window shows the terminal now, or only its conversation.
    func setFollows(_ follows: Bool) {
        guard self.follows != follows else { return }
        self.follows = follows
        check?.cancel()
        elsewhere = false
        tooSmall = nil
        if follows { stage.grid = nil } else { settleBehind() }
        pipe?.setFollows(follows: follows)
    }

    /// Nobody sees the terminal: it stays as it is, unless the agent has too
    /// little room there to draw what the hub reads.
    private func settleBehind() {
        let has = state.map { ScreenSize(cols: $0.cols, rows: $0.rows) }
        let right = unseenSize(has: has)
        let shown = has ?? right
        let cell = grid.cell.width > 0 ? grid.cell : self.cell ?? .zero
        if cell.width > 0 {
            stage.grid = CGSize(
                width: CGFloat(shown.cols) * cell.width, height: CGFloat(shown.rows) * cell.height)
        }
        // Once for each size: a device that takes it back meanwhile shows it.
        if let has, has != right, has != tooSmall, control {
            tooSmall = has
            pipe?.claim(cols: right.cols, rows: right.rows)
        }
    }

    /// Whether the terminal has another size than the one this window gives
    /// it. Right after this window changed, the hub's word of it is still on
    /// its way, so a difference has to last.
    private func settleSize() {
        guard follows else { return settleBehind() }
        check?.cancel()
        guard let state, let own else { return }
        if (Int(state.cols), Int(state.rows)) == own {
            if elsewhere {
                elsewhere = false
                stage.grid = nil
            }
        } else if elsewhere {
            stage.grid = size(of: state)
        } else {
            check = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(400))
                guard !Task.isCancelled, let self, let state = self.state else { return }
                self.elsewhere = true
                self.stage.grid = self.size(of: state)
            }
        }
    }

    /// How large the surface must be to have the terminal's size.
    private func size(of state: TerminalState) -> CGSize {
        CGSize(
            width: CGFloat(state.cols) * grid.cell.width,
            height: CGFloat(state.rows) * grid.cell.height)
    }

    /// Gives the terminal this window's size again, which another device
    /// took.
    func takeBack() {
        guard follows, elsewhere, control else { return }
        elsewhere = false
        stage.grid = nil
        guard let pipe, let own else { return }
        pipe.claim(cols: UInt16(clamping: own.columns), rows: UInt16(clamping: own.rows))
    }

    func setDark(_ dark: Bool) {
        pipe?.setDark(dark: dark)
    }

    // MARK: - Keys and text

    func focus() {
        guard let surface, let window = surface.window, window.firstResponder !== surface else {
            return
        }
        window.makeFirstResponder(surface)
    }

    /// Types a key: to an agent in Normal mode as it is, else through the
    /// input method.
    func press(_ event: NSEvent) {
        takeBack()
        guard let surface else { return }
        if state?.typing == .normal {
            surface.press(latin: event)
        } else {
            surface.keyDown(with: event)
        }
    }

    func release(_ event: NSEvent) {
        surface?.keyUp(with: event)
    }

    /// How its text is set, for the text shown in its place.
    var face: TerminalFace? {
        guard let font = surface?.font else { return nil }
        return TerminalFace(
            font: font, cell: grid.cell, inset: CGPoint(x: Self.margin, y: Self.margin))
    }

    /// The room around the characters of a terminal that fills its window.
    nonisolated static let margin = Space.x8

    /// Everything the terminal holds, a line each: what scrolled away, then
    /// every row of the screen, empty ones too; and which of them the cursor
    /// is in.
    var lines: (rows: [String], cursor: Int) {
        guard let surface else { return ([""], 0) }
        let above = surface.scrolledAway
        return (above + surface.screenRows, above.count + surface.cursorRow)
    }
}

/// How much of a terminal a view shows.
enum TerminalPart: Equatable {
    /// All of it, with some room around the characters.
    case whole
    /// From this row on, as many as the view is tall.
    case rows(from: Int)
    /// Nothing: a conversation without anything of the terminal in it. The
    /// program goes on at its size.
    case none
}

/// Holds a surface and shows as much of it as is asked for. The surface has
/// the size of `room` either way: how much is on show, and where, never
/// resizes the program.
final class TerminalStage: NSView {
    fileprivate(set) var surface: GhosttySurfaceView? {
        didSet {
            guard oldValue !== surface else { return }
            oldValue?.removeFromSuperview()
            if let surface { addSubview(surface) }
            needsLayout = true
        }
    }
    /// Runs when it came on screen: only then can it take the keyboard.
    var onWindow: (() -> Void)?
    /// The space for the terminal's characters.
    private var room = CGSize.zero
    private var part = TerminalPart.whole
    /// The surface's size when another device decides the terminal's.
    fileprivate var grid: CGSize? { didSet { if oldValue != grid { arrange() } } }

    init() {
        super.init(frame: .zero)
        clipsToBounds = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("TerminalStage is created in code")
    }

    override var isFlipped: Bool { true }

    func show(_ part: TerminalPart, room: CGSize) {
        guard self.part != part || self.room != room else { return }
        self.part = part
        self.room = room
        arrange()
    }

    override func layout() {
        super.layout()
        arrange()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { onWindow?() }
    }

    private func arrange() {
        guard let surface, room.width > 0, room.height > 0 else { return }
        let size = grid ?? room
        let origin: CGPoint
        switch part {
        case .whole:
            // Of a terminal that is taller than the window, its end is shown.
            origin = CGPoint(
                x: SessionTerminal.margin,
                y: SessionTerminal.margin + min(0, room.height - size.height))
        case .rows(let first):
            origin = CGPoint(x: 0, y: -CGFloat(first) * surface.grid.cell.height)
        case .none:
            origin = .zero
        }
        surface.onShow = part != .none
        let frame = CGRect(origin: origin, size: size)
        if surface.frame != frame { surface.frame = frame }
        surface.fitNow()
    }
}

/// Shows a terminal, or a part of it, in SwiftUI. One that is shown again
/// elsewhere moves there.
struct TerminalView: NSViewRepresentable {
    let terminal: SessionTerminal
    var part = TerminalPart.whole
    /// The space the terminal has for its characters, whatever is shown.
    let room: CGSize

    func makeNSView(context: Context) -> TerminalPlace {
        TerminalPlace()
    }

    func updateNSView(_ place: TerminalPlace, context: Context) {
        place.show(terminal, part: part, room: room)
    }
}

/// A place a terminal can be in. There is one stage for each terminal, and
/// it goes to the place that came on screen last: while one takes the turn
/// of another, both are there for a moment.
final class TerminalPlace: NSView {
    private var terminal: SessionTerminal?
    private var part = TerminalPart.whole
    private var room = CGSize.zero

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { take() }
    }

    override func layout() {
        super.layout()
        if let stage = terminal?.stage, stage.superview === self { stage.frame = bounds }
    }

    func show(_ terminal: SessionTerminal, part: TerminalPart, room: CGSize) {
        self.part = part
        self.room = room
        if self.terminal !== terminal {
            if let old = self.terminal?.stage, old.superview === self { old.removeFromSuperview() }
            self.terminal = terminal
            if window != nil { take() }
        } else if terminal.stage.superview === self {
            terminal.stage.show(part, room: room)
        }
    }

    private func take() {
        guard let stage = terminal?.stage else { return }
        stage.frame = bounds
        addSubview(stage)
        stage.show(part, room: room)
    }
}

/// Hears of a terminal on the client core's threads and passes it on, in
/// order, to the main actor.
private final class PipeEvents: TerminalPipeListener {
    enum Event: Sendable {
        case state(TerminalState)
        case detached(String?)
    }

    private let deliver: @MainActor @Sendable (Event) -> Void

    init(_ deliver: @escaping @MainActor @Sendable (Event) -> Void) {
        self.deliver = deliver
    }

    func state(state: TerminalState) { post(.state(state)) }
    func detached(reason: String?) { post(.detached(reason)) }

    private func post(_ event: Event) {
        DispatchQueue.main.async { [deliver] in
            MainActor.assumeIsolated { deliver(event) }
        }
    }
}
