import Foundation
import HubSession
import MphantFFI
import Observation

/// A session's terminal as this phone shows it, live, whether as a whole or
/// only the rows where its agent takes input.
@MainActor
@Observable
final class LiveTerminal: TerminalTyping {
    /// Counts up whenever what it shows changed.
    private(set) var version = 0
    /// Its size and who reads what is typed; `nil` until the hub said so.
    private(set) var state: TerminalState?
    /// Why it cannot be shown, or that it ended.
    private(set) var problem: String?
    /// It was shown, and ended.
    private(set) var ended = false
    /// Ctrl and Alt, held for the next key.
    var ctrl = false
    var alt = false
    /// The size a terminal that fits this phone has.
    @ObservationIgnored private var phone: ScreenSize?
    /// Whether the terminal has this phone's size rather than the one the
    /// desktop gave it.
    private(set) var fits = false
    @ObservationIgnored private(set) var screen: LiveScreen?

    /// Whether the user looks at what scrolled away, not at the end.
    var isAway = false
    /// How many lines under what is in sight there are then.
    @ObservationIgnored var below: CGFloat = 0
    /// Grows each time the end is asked for.
    private(set) var returns = 0

    /// What is said when it ended without a reason.
    @ObservationIgnored private let ending: String

    init(ending: String = String(localized: "This session has ended.")) {
        self.ending = ending
    }

    /// Shows a session's terminal at the size it has. It is attached again by
    /// itself whenever the connection comes back.
    func open(_ session: String, on machine: HubSession, colors: TerminalColors) {
        open {
            try machine.liveScreen(session: session, size: $0, colors: colors, listener: $1)
        }
    }

    /// Shows what `make` opens, for a size or, without one, at the size it has.
    private func open(_ make: (ScreenSize?, any LiveScreenListener) throws -> LiveScreen) {
        guard screen == nil else { return }
        do {
            screen = try make(fits ? phone : nil, ScreenEvents(live: self))
            problem = nil
        } catch {
            problem = error.userMessage
        }
    }

    /// Shows a terminal of this phone's alone, which takes a while to open.
    func open(
        _ make: (ScreenSize, any LiveScreenListener) async throws -> LiveScreen,
        failed: (any Error) -> String
    ) async {
        fits = true
        screen = nil
        state = nil
        problem = nil
        ended = false
        do {
            let size = phone ?? ScreenSize(cols: 48, rows: 24)
            let screen = try await make(size, ScreenEvents(live: self))
            self.screen = screen
            if let phone, phone != size { screen.fit(size: phone) }
            changed()
        } catch {
            if !Task.isCancelled { problem = failed(error) }
        }
    }

    func returnToEnd() {
        returns += 1
        isAway = false
    }

    /// Stops showing it; the session goes on.
    func close() {
        screen = nil
    }

    /// How large a terminal would fit this phone now.
    func measured(_ size: ScreenSize) {
        guard phone != size else { return }
        phone = size
        if fits { screen?.fit(size: size) }
    }

    /// Gives the terminal this phone's size, or leaves the size to whoever
    /// else shows it.
    func fit(_ fits: Bool) {
        guard self.fits != fits else { return }
        self.fits = fits
        screen?.fit(size: fits ? phone : nil)
    }

    /// Behind a conversation nobody sees the terminal: it has the room the hub
    /// needs to read what the agent draws, whatever fits this phone.
    func fitUnseen() {
        fits = false
        let has = state.map { ScreenSize(cols: $0.cols, rows: $0.rows) }
        screen?.fit(size: unseenSize(has: has))
    }

    fileprivate func changed() {
        guard let screen else { return }
        let state = screen.state()
        if self.state != state { self.state = state }
        version += 1
    }

    fileprivate func detached(_ reason: String?) {
        problem = reason ?? ending
        ended = true
    }

    // MARK: - Typing

    func type(_ text: String) {
        guard let screen else { return }
        // Held, a modifier makes a key of the next character.
        if ctrl || alt, let first = text.first {
            press(String(first))
            let rest = String(text.dropFirst())
            if !rest.isEmpty { screen.text(text: rest) }
            return
        }
        screen.text(text: text)
    }

    func press(_ key: String, ctrl: Bool = false, alt: Bool = false, shift: Bool = false) {
        screen?.press(key: key, ctrl: ctrl || self.ctrl, alt: alt || self.alt, shift: shift)
        self.ctrl = false
        self.alt = false
    }

    func paste(_ text: String) {
        screen?.paste(text: text)
    }

    func scroll(_ lines: Int) {
        _ = screen?.scroll(lines: Int32(clamping: lines))
    }

    func typingChanged() {}

    /// The rows of the screen now, as text.
    var shown: String {
        guard let screen, let state else { return "" }
        let rows = UInt32(state.rows)
        return plainText(
            screen.rows(first: screen.total() - min(screen.total(), rows), count: rows))
    }
}

/// What is on some lines of a terminal, as text.
func plainText(_ rows: [ScreenLine]) -> String {
    rows.map { row in
        String(row.runs.map(\.text).joined().reversed().drop(while: \.isWhitespace).reversed())
    }
    .joined(separator: "\n").trimmingCharacters(in: .newlines)
}

/// Hears the terminal on the client core's threads, for the main actor.
private final class ScreenEvents: LiveScreenListener {
    private weak let live: LiveTerminal?

    init(live: LiveTerminal) {
        self.live = live
    }

    func changed() {
        Task { @MainActor [weak live] in live?.changed() }
    }

    func detached(reason: String?) {
        Task { @MainActor [weak live] in live?.detached(reason) }
    }
}
