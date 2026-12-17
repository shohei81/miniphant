import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// A session reached only through its hub: the terminal's text, refreshed
/// about once a second, with a composer and quick keys. Hubs do not offer
/// an interactive stream yet.
struct RemoteSessionView: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    /// Set when a session on this Mac falls back to this view; says why.
    let notice: String?

    @ViewState private var screen = ""
    @ViewState private var readError: String?
    @ViewState private var draft = ""
    @ViewState private var actionError: String?
    @ViewState private var busy = false
    /// True while the text is searched and the search field is on show.
    @ViewState private var finding = false
    @ViewState private var needle = ""
    /// The match the search is at, counted from 0 at the newest one.
    @ViewState private var at = 0
    /// Where that match stands in the text, for the scroll view to go to.
    @ViewState private var matchFrame: CGRect?
    @ViewState private var scrollRequests = 0
    @ViewState private var focusRequests = 0
    /// Bumped when the keyboard is asked into this pane, for the composer.
    @ViewState private var composerFocusRequests = 0
    @Environment(\.pane) private var pane

    private static let lines: UInt32 = 200

    var body: some View {
        let found = finding ? SearchMarks.ranges(of: needle, in: screen).count : 0
        // Matches are counted from the newest, the last in the text.
        let current = found > 0 ? min(at, found - 1) : nil
        VStack(spacing: 0) {
            notes
            ScrollView([.vertical, .horizontal]) {
                MarkedText(screen)
                    .text(.mono)
                    .textSelection(.enabled)
                    .fixedSize()
                    .background(MatchScroller(match: matchFrame, requests: scrollRequests))
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x14)
                    .overlayScrollers()
                    .environment(
                        \.searchMarks,
                        found > 0
                            ? SearchMarks(
                                needle: needle,
                                current: current.map { .init(match: found - 1 - $0) })
                            : nil)
            }
            .defaultScrollAnchor(.bottomLeading)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            controls
        }
        .overlay(alignment: .topTrailing) {
            if finding {
                SearchField(
                    text: $needle, total: found, current: current, focusRequests: focusRequests,
                    onNext: { step(1) }, onPrevious: { step(-1) }, onClose: endFind
                )
                .padding(Space.x12)
            }
        }
        // Reading restarts whenever the connection comes back.
        .task(id: machine.state == .connected) { await poll() }
        .onKeyboardRequest(model) { composerFocusRequests += 1 }
        .onChange(of: model.findRequest) { _, request in
            guard pane.focused else { return }
            switch request.kind {
            case .open: find()
            case .next: finding ? step(1) : find()
            case .previous: finding ? step(-1) : find()
            }
        }
        // A search starts at the newest match.
        .onChange(of: needle) { show(0) }
    }

    // MARK: - Search

    private func find() {
        finding = true
        focusRequests += 1
        show(at)
    }

    private func endFind() {
        finding = false
        matchFrame = nil
        model.focusPrompt()
    }

    /// Goes on by `offset` matches towards older text, and round again.
    private func step(_ offset: Int) {
        let found = SearchMarks.ranges(of: needle, in: screen).count
        guard found > 0 else { return }
        show((min(at, found - 1) + offset + found) % found)
    }

    /// Makes the match `position` from the newest the current one and
    /// brings it into view.
    private func show(_ position: Int) {
        let found = SearchMarks.ranges(of: needle, in: screen)
        at = found.isEmpty ? 0 : min(position, found.count - 1)
        matchFrame = found.isEmpty ? nil : Self.frame(of: found[found.count - 1 - at], in: screen)
        if matchFrame != nil { scrollRequests += 1 }
    }

    /// Where `range` of `text` stands when the text is set as it is here:
    /// in the monospace level, its lines one above the other and unbroken.
    private static func frame(of range: Range<String.Index>, in text: String) -> CGRect {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = TextStyle.mono.leading
        let storage = NSTextStorage(
            string: text,
            attributes: [
                .font: NSFont.monospacedSystemFont(ofSize: TextStyle.mono.size, weight: .regular),
                .paragraphStyle: paragraph,
            ])
        let layout = NSLayoutManager()
        let container = NSTextContainer(
            size: CGSize(
                width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        let glyphs = layout.glyphRange(
            forCharacterRange: NSRange(range, in: text), actualCharacterRange: nil)
        return layout.boundingRect(forGlyphRange: glyphs, in: container)
    }

    /// Why this is not the real terminal, and what is wrong with the
    /// connection, above the text they are about.
    @ViewBuilder
    private var notes: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            if let notice {
                DetailText(notice)
            }
            switch machine.state {
            case .connected:
                if let readError { ErrorLine(message: readError, style: .detail) }
            case .connecting:
                LoadingLine(text: "Connecting")
            case .retrying(let reason):
                ErrorLine(message: "Not connected: \(reason)", style: .detail)
            case .rejected, .untrusted, .linkMissing:
                EmptyView()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x14)
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            Composer(
                text: $draft,
                placeholder: machine.control
                    ? "Message \(session.agent)" : "This device is paired read-only",
                isEnabled: machine.control, focusRequests: composerFocusRequests,
                onSend: send)
            HStack(spacing: Space.x6) {
                ForEach(SessionKey.all) { key in
                    Button(key.label) { press(key) }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .help("Press \(key.name) in the session")
                        .accessibilityLabel(key.name)
                }
            }
            .disabled(busy || !machine.control)
            if let actionError {
                ErrorLine(message: actionError)
            } else if let note = model.unsent[ref]?.note {
                DetailText(note)
            }
        }
        .dock()
        .onAppear {
            // A first message the session did not take when it opened.
            if draft.isEmpty, let held = model.unsent[ref] { draft = held.text }
        }
    }

    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }

    private func poll() async {
        guard machine.state == .connected else { return }
        while !Task.isCancelled {
            do {
                let text = try await machine.read(session: session.id, lines: Self.lines)
                // Trailing blank lines would push the last output out of view.
                let trimmed = text.replacing(/\s+\z/, with: "")
                if trimmed != screen { screen = trimmed }
                readError = nil
            } catch {
                readError = error.userMessage
            }
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        perform {
            try await machine.prompt(text, session: session.id)
            draft = ""
            model.unsent[ref] = nil
        }
    }

    private func press(_ key: SessionKey) {
        perform { try await machine.press([key.name], session: session.id) }
    }

    /// Runs a hub command and shows its refusal or failure under the composer.
    private func perform(_ command: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await command()
                actionError = nil
            } catch {
                actionError = error.userMessage
            }
            busy = false
        }
    }
}

/// A key the hub can press in a session, named as its protocol names it.
struct SessionKey: Identifiable {
    let name: String
    let label: String
    var id: String { name }

    static let all = [
        SessionKey(name: "enter", label: "Enter"),
        SessionKey(name: "esc", label: "Esc"),
        SessionKey(name: "tab", label: "Tab"),
        SessionKey(name: "up", label: "↑"),
        SessionKey(name: "down", label: "↓"),
        SessionKey(name: "1", label: "1"),
        SessionKey(name: "2", label: "2"),
        SessionKey(name: "3", label: "3"),
        SessionKey(name: "y", label: "y"),
        SessionKey(name: "n", label: "n"),
    ]

    /// The keys that answer what an agent asks; the rest move around.
    static let answers = ["1", "2", "3", "y", "n", "enter", "esc"].compactMap { name in
        all.first { $0.name == name }
    }
}

/// Brings the match a search is at into view. It lies behind the text, at
/// the text's size, and moves the AppKit scroll view the text is in: the
/// text is one piece, so there is nothing inside it SwiftUI could scroll to.
private struct MatchScroller: NSViewRepresentable {
    /// Where the match stands in the text, from its top left corner.
    let match: CGRect?
    /// Bumped for every time the match is to be brought into view.
    let requests: Int

    func makeNSView(context: Context) -> Probe {
        Probe()
    }

    func updateNSView(_ probe: Probe, context: Context) {
        guard probe.requests != requests else { return }
        probe.requests = requests
        guard let match else { return }
        // Once the text is laid out at its new size.
        DispatchQueue.main.async { probe.show(match) }
    }

    final class Probe: NSView {
        var requests = 0

        override var isFlipped: Bool { true }

        /// Scrolls so the match is in the middle of the height, and the
        /// start of its line stays in view when the line is short enough.
        func show(_ match: CGRect) {
            guard let visible = enclosingScrollView?.contentView.bounds.size else { return }
            let x = match.maxX + Space.x48 <= visible.width ? 0 : match.minX - Space.x48
            scrollToVisible(
                CGRect(
                    x: x, y: match.midY - visible.height / 2, width: Size.line,
                    height: visible.height))
        }
    }
}
