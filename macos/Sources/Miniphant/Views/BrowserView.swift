import AppKit
import MphantFFI
import SwiftUI

/// A bot's browser in place of its conversation: the page as the hub sends
/// it, the way to take it over and hand it back, and what the bot waits for
/// the user to allow there. A device paired read-only watches only.
struct BrowserView: View {
    let model: AppModel
    let machine: MachineConnection
    let bot: Bot

    /// The browser this view asked the connection for.
    @ViewState private var browser: BotBrowser?
    /// The address typed while the user has the browser.
    @ViewState private var address = ""
    @FocusState private var typingAddress: Bool
    @ViewState private var busy = false
    @Environment(\.theme) private var theme

    private var ref: BotRef { BotRef(machine: machine.id, bot: bot.name) }

    private var canTakeOver: Bool {
        machine.state == .connected && machine.control
    }

    var body: some View {
        VStack(spacing: 0) {
            // Esc is the page's while the user has the browser.
            BackToChat(model: model, bot: bot, escape: browser?.held != true)
            VStack(spacing: Space.x12) {
                if let browser {
                    bar(browser)
                    screen(browser)
                    below(browser)
                } else {
                    Spacer()
                }
            }
            .padding(.horizontal, Space.x24)
            .padding(.bottom, Space.x16)
        }
        // Again whenever the connection comes back or the browser opens.
        .task(id: Watch(connected: machine.state == .connected, open: bot.browser)) {
            let browser = machine.browser(for: bot.name)
            self.browser = browser
            await machine.watch(browser)
        }
        .onDisappear {
            if let browser { machine.leave(browser) }
        }
    }

    private struct Watch: Hashable {
        let connected: Bool
        let open: Bool
    }

    // MARK: - Bar

    /// The page shown, or its address to change while the user has it, and
    /// the one thing to do with the browser.
    @ViewBuilder
    private func bar(_ browser: BotBrowser) -> some View {
        HStack(spacing: Space.x8) {
            if browser.held {
                TextField(
                    "Address", text: $address,
                    prompt: Text("Address").foregroundStyle(theme.tertiary)
                )
                .labelsHidden()
                .accessibilityLabel("Address")
                .focused($typingAddress)
                .onSubmit { open(address, in: browser) }
                .fieldBox()
                Button("Hand back") { handBack(browser) }
                    .buttonStyle(.pill(.primary))
                    .disabled(busy)
                    .help("Let \(bot.title) use its browser again")
            } else if browser.phase == .closed {
                // What there is to do is under the note that says so.
                Spacer()
            } else {
                page(browser.frame)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if canTakeOver {
                    Button("Take over") { takeOver(browser) }
                        .buttonStyle(.pill)
                        .disabled(busy)
                        .help("Use the browser yourself; \(bot.title) waits until you hand it back")
                } else if machine.state == .connected {
                    DetailText("This device is paired read-only")
                }
            }
        }
        .frame(minHeight: Size.button)
        .onChange(of: browser.held) { _, held in
            if held { address = browser.frame.map { Self.shown($0.url) } ?? "" }
        }
        // The page's address, except while the user types another.
        .onChange(of: browser.frame?.url) { _, url in
            if let url, !typingAddress { address = Self.shown(url) }
        }
    }

    /// An address as the field shows it: a blank page has none, so the
    /// user types one straight away.
    private static func shown(_ url: String) -> String {
        url == "about:blank" ? "" : url
    }

    /// The page's title and address on one line.
    @ViewBuilder
    private func page(_ frame: BrowserFrame?) -> some View {
        if let frame {
            HStack(spacing: Space.x8) {
                if !frame.title.isEmpty {
                    Text(frame.title)
                        .text(.body, .medium)
                        .lineLimit(1)
                        .layoutPriority(1)
                }
                Text(frame.url)
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .textSelection(.enabled)
            .accessibilityElement(children: .combine)
        }
    }

    // MARK: - Screen

    @ViewBuilder
    private func screen(_ browser: BotBrowser) -> some View {
        ZStack(alignment: .bottomLeading) {
            switch browser.phase {
            case .closed:
                EmptyNote(text: closedNote) {
                    if canTakeOver {
                        Button("Take over") { takeOver(browser) }
                            .buttonStyle(.pill)
                            .disabled(busy)
                            .help(
                                "Open the browser and use it yourself, e.g. to sign in to a site for \(bot.title)"
                            )
                    }
                }
            case .waiting:
                LoadingLine(text: "Waiting for the browser's picture")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .showing:
                BrowserScreen(browser: browser, line: NSColor(theme.line))
                    .accessibilityLabel(browser.frame.map { "The page \($0.title)" } ?? "The page")
                if !browser.composing.isEmpty {
                    Text(browser.composing)
                        .text(.body)
                        .padding(.horizontal, Space.x12)
                        .padding(.vertical, Space.x6)
                        .background(theme.background, in: RoundedRectangle(cornerRadius: Radius.control))
                        .overlay(RoundedRectangle(cornerRadius: Radius.control).strokeBorder(theme.line, lineWidth: Size.line))
                        .padding(Space.x12)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var closedNote: String {
        if machine.state != .connected { return "Reconnecting to “\(machine.name)”" }
        return canTakeOver
            ? "The browser is closed. It opens when \(bot.title) uses it, or when you take it over."
            : "The browser is closed. It opens when \(bot.title) uses it."
    }

    // MARK: - Below

    /// What fails, and what the bot waits for the user to allow.
    @ViewBuilder
    private func below(_ browser: BotBrowser) -> some View {
        let pending = model.approvals.filter {
            $0.machine === machine && $0.approval.bot == bot.name
        }
        if browser.failure != nil || !pending.isEmpty {
            VStack(alignment: .leading, spacing: Space.x12) {
                if let failure = browser.failure {
                    ErrorLine(message: failure)
                }
                ForEach(Array(pending.enumerated()), id: \.element.id) { index, pending in
                    // Hand back stays the one primary button while the user
                    // has the browser.
                    ApprovalCard(
                        model: model, pending: pending, primary: index == 0 && !browser.held,
                        offersBrowser: false)
                }
            }
            .frame(maxWidth: Size.column)
            .frame(maxWidth: .infinity)
        }
    }

    // MARK: - Actions

    private func takeOver(_ browser: BotBrowser) {
        run(browser) { try await machine.takeOver(browser) }
    }

    private func handBack(_ browser: BotBrowser) {
        run(browser) { try await machine.handBack(browser) }
    }

    /// Opens an address in the tab shown; one without a scheme is taken as
    /// https.
    private func open(_ typed: String, in browser: BotBrowser) {
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let url = text.contains("://") ? text : "https://\(text)"
        browser.send(.navigate(url: url))
    }

    /// The hub's refusal, such as a hub too old for browsers, is shown
    /// under the browser in its own words.
    private func run(_ browser: BotBrowser, _ work: @escaping () async throws -> Void) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await work()
            } catch {
                browser.failure = error.userMessage
            }
            busy = false
        }
    }
}

// MARK: - The picture

/// The latest picture of the page, fitted into the space it has. While the
/// user has the browser, the pointer, the wheel and the keyboard over it go
/// to the page, in the picture's pixels.
private struct BrowserScreen: NSViewRepresentable {
    let browser: BotBrowser
    let line: NSColor

    func makeNSView(context: Context) -> BrowserScreenView {
        BrowserScreenView()
    }

    func updateNSView(_ view: BrowserScreenView, context: Context) {
        view.update(browser: browser, line: line)
    }
}

final class BrowserScreenView: NSView, @preconcurrency NSTextInputClient {
    /// The picture last drawn, and its number.
    private var shown: CGImage?
    private var shownSeq: UInt64?
    private var line = NSColor.clear
    private var browser: BotBrowser?
    private var interactive = false
    /// Where the pointer last went down, in the view, for the input
    /// method's candidates.
    private var lastPoint = NSPoint.zero
    /// Whether the key event being handled typed into an input method's
    /// composition, so its result is text rather than a key.
    private var composed = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not used")
    }

    override var isFlipped: Bool { true }

    func update(browser: BotBrowser, line: NSColor) {
        self.browser = browser
        if self.line != line {
            self.line = line
            needsDisplay = true
        }
        let held = browser.held
        if held != interactive {
            interactive = held
            window?.invalidateCursorRects(for: self)
            if held {
                // Keys go to the page as soon as the user has it.
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.interactive else { return }
                    self.window?.makeFirstResponder(self)
                }
            } else {
                if window?.firstResponder === self { window?.makeFirstResponder(nil) }
                inputContext?.discardMarkedText()
            }
        }
        if let image = browser.image, shown !== image {
            shown = image
            shownSeq = browser.frame?.seq
            needsDisplay = true
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let shown, let context = NSGraphicsContext.current?.cgContext else { return }
        let rect = fitted
        let outline = NSBezierPath(roundedRect: rect, xRadius: Radius.control, yRadius: Radius.control)
        NSGraphicsContext.saveGraphicsState()
        outline.addClip()
        // Flipped back, as Core Graphics draws images bottom up.
        context.translateBy(x: 0, y: rect.maxY + rect.minY)
        context.scaleBy(x: 1, y: -1)
        context.interpolationQuality = .high
        context.draw(shown, in: rect)
        NSGraphicsContext.restoreGraphicsState()
        line.setStroke()
        let border = NSBezierPath(
            roundedRect: rect.insetBy(dx: Size.line / 2, dy: Size.line / 2),
            xRadius: Radius.control, yRadius: Radius.control)
        border.lineWidth = Size.line
        border.stroke()
        // The picture is on screen: the next may come.
        if let seq = shownSeq {
            DispatchQueue.main.async { [weak browser] in browser?.drawn(seq) }
        }
    }

    /// The picture at the largest size that fits, centred.
    private var fitted: CGRect {
        let size = pictureSize
        guard size.width > 0, size.height > 0, bounds.width > 0, bounds.height > 0 else {
            return .zero
        }
        let scale = min(bounds.width / size.width, bounds.height / size.height)
        let width = (size.width * scale).rounded()
        let height = (size.height * scale).rounded()
        return CGRect(
            x: ((bounds.width - width) / 2).rounded(), y: ((bounds.height - height) / 2).rounded(),
            width: width, height: height)
    }

    /// The picture's size in the pixels input is given in.
    private var pictureSize: CGSize {
        if let frame = browser?.frame, frame.width > 0, frame.height > 0 {
            return CGSize(width: CGFloat(frame.width), height: CGFloat(frame.height))
        }
        guard let image = shown else { return .zero }
        return CGSize(width: image.width, height: image.height)
    }

    // MARK: Pointer

    override var acceptsFirstResponder: Bool { interactive }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { interactive }

    override func resetCursorRects() {
        if interactive { addCursorRect(fitted, cursor: .arrow) }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    /// The event's place in the picture's pixels; `nil` outside the picture.
    private func place(of event: NSEvent, clamped: Bool = false) -> (x: Int32, y: Int32)? {
        let point = convert(event.locationInWindow, from: nil)
        let rect = fitted
        guard rect.width > 0, clamped || rect.contains(point) else { return nil }
        let size = pictureSize
        let x = min(max(point.x - rect.minX, 0), rect.width - 1) / rect.width * size.width
        let y = min(max(point.y - rect.minY, 0), rect.height - 1) / rect.height * size.height
        return (Int32(x), Int32(y))
    }

    private func pointer(
        _ action: PointerAction, _ button: PointerButton, _ event: NSEvent, clamped: Bool = false
    ) {
        guard interactive, let browser, let at = place(of: event, clamped: clamped) else { return }
        browser.send(
            .pointer(
                action: action, x: at.x, y: at.y, button: button,
                clicks: UInt32(max(1, action == .move ? 0 : event.clickCount))))
    }

    override func mouseDown(with event: NSEvent) {
        guard interactive else { return super.mouseDown(with: event) }
        window?.makeFirstResponder(self)
        lastPoint = convert(event.locationInWindow, from: nil)
        pointer(.down, .left, event)
    }

    override func mouseDragged(with event: NSEvent) {
        pointer(.move, .left, event, clamped: true)
    }

    override func mouseUp(with event: NSEvent) {
        pointer(.up, .left, event, clamped: true)
    }

    override func mouseMoved(with event: NSEvent) {
        pointer(.move, PointerButton.none, event)
    }

    override func rightMouseDown(with event: NSEvent) {
        guard interactive else { return super.rightMouseDown(with: event) }
        pointer(.down, .right, event)
    }

    override func rightMouseDragged(with event: NSEvent) {
        pointer(.move, .right, event, clamped: true)
    }

    override func rightMouseUp(with event: NSEvent) {
        pointer(.up, .right, event, clamped: true)
    }

    override func otherMouseDown(with event: NSEvent) {
        guard interactive else { return super.otherMouseDown(with: event) }
        pointer(.down, .middle, event)
    }

    override func otherMouseDragged(with event: NSEvent) {
        pointer(.move, .middle, event, clamped: true)
    }

    override func otherMouseUp(with event: NSEvent) {
        pointer(.up, .middle, event, clamped: true)
    }

    override func scrollWheel(with event: NSEvent) {
        guard interactive, let browser, let at = place(of: event) else {
            return super.scrollWheel(with: event)
        }
        // The page moves under the fingers as far as the picture does; a
        // wheel's line is about as far as a browser scrolls for one.
        let line: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 40
        let scale = pictureSize.width / max(fitted.width, 1)
        let dx = Int32((-event.scrollingDeltaX * line * scale).rounded())
        let dy = Int32((-event.scrollingDeltaY * line * scale).rounded())
        guard dx != 0 || dy != 0 else { return }
        browser.send(.wheel(x: at.x, y: at.y, dx: dx, dy: dy))
    }

    // MARK: Keyboard

    /// Edit › Paste, and Command-V: the clipboard's text goes into the page.
    /// The view is the first responder only while the user has the browser.
    @objc func paste(_ sender: Any?) {
        guard interactive, let text = NSPasteboard.general.string(forType: .string), !text.isEmpty
        else { return }
        browser?.send(.text(text: text))
    }

    override func keyDown(with event: NSEvent) {
        guard interactive else { return super.keyDown(with: event) }
        // Commands stay the app's; Paste comes through `paste(_:)`.
        if event.modifierFlags.contains(.command) { return super.keyDown(with: event) }
        composed = hasMarkedText()
        interpretKeyEvents([event])
    }

    /// Keys the page should hear as keys, by the editing command macOS
    /// makes of them.
    private static let commandKeys: [Selector: String] = [
        #selector(insertNewline(_:)): "Enter",
        #selector(insertLineBreak(_:)): "Enter",
        #selector(insertTab(_:)): "Tab",
        #selector(insertBacktab(_:)): "Tab",
        #selector(deleteBackward(_:)): "Backspace",
        #selector(deleteForward(_:)): "Delete",
        #selector(cancelOperation(_:)): "Escape",
        #selector(moveLeft(_:)): "ArrowLeft",
        #selector(moveRight(_:)): "ArrowRight",
        #selector(moveUp(_:)): "ArrowUp",
        #selector(moveDown(_:)): "ArrowDown",
        #selector(moveToBeginningOfLine(_:)): "Home",
        #selector(moveToEndOfLine(_:)): "End",
        #selector(scrollToBeginningOfDocument(_:)): "Home",
        #selector(scrollToEndOfDocument(_:)): "End",
        #selector(moveToBeginningOfDocument(_:)): "Home",
        #selector(moveToEndOfDocument(_:)): "End",
        #selector(scrollPageUp(_:)): "PageUp",
        #selector(scrollPageDown(_:)): "PageDown",
        #selector(pageUp(_:)): "PageUp",
        #selector(pageDown(_:)): "PageDown",
    ]

    override func doCommand(by selector: Selector) {
        guard let key = Self.commandKeys[selector] else { return }
        browser?.send(.key(key: key))
    }

    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        let wasComposing = composed || hasMarkedText()
        browser?.composing = ""
        composed = false
        guard !text.isEmpty else { return }
        // A single character typed straight goes as a key, so the page
        // hears it pressed; what an input method made goes as text.
        if !wasComposing, text.count == 1 {
            browser?.send(.key(key: text))
        } else {
            browser?.send(.text(text: text))
        }
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        browser?.composing = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
    }

    func unmarkText() {
        browser?.composing = ""
    }

    func hasMarkedText() -> Bool {
        !(browser?.composing.isEmpty ?? true)
    }

    func markedRange() -> NSRange {
        let length = (browser?.composing as NSString?)?.length ?? 0
        return length == 0
            ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: length)
    }

    func selectedRange() -> NSRange {
        NSRange(location: NSNotFound, length: 0)
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?)
        -> NSAttributedString?
    {
        nil
    }

    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    /// The input method's candidates open where the user last clicked.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        let inWindow = convert(
            NSRect(origin: lastPoint, size: NSSize(width: 1, height: 20)), to: nil)
        return window?.convertToScreen(inWindow) ?? .zero
    }
}

// MARK: - Approvals in the browser

/// What a step in a bot's browser waits for the user to allow, read from
/// the hub's approval: the page, the element acted on, and what the form
/// holds, with passwords and card numbers already hidden by the hub.
struct BrowserAsk {
    struct Field: Hashable {
        let label: String
        var value: String
    }

    /// The step, without the connector's name before it.
    let action: String
    let page: String
    let element: String?
    let fields: [Field]

    private static let connector = "browser: "
    private static let pageLabel = "Page: "
    private static let elementLabel = "Element: "
    private static let formLabel = "Form:"
    private static let fieldIndent = "  "

    /// `nil` for an approval of anything else.
    init?(_ approval: Approval) {
        let lines = approval.detail.split(separator: "\n", omittingEmptySubsequences: false)
        guard approval.title.hasPrefix(Self.connector), let first = lines.first,
            first.hasPrefix(Self.pageLabel)
        else { return nil }
        action = String(approval.title.dropFirst(Self.connector.count))
        page = String(first.dropFirst(Self.pageLabel.count))
        var element: String?
        var fields: [Field] = []
        var inForm = false
        for line in lines.dropFirst() {
            if inForm, line.hasPrefix(Self.fieldIndent) {
                let field = line.dropFirst(Self.fieldIndent.count)
                if let colon = field.range(of: ": ") {
                    fields.append(
                        Field(
                            label: String(field[..<colon.lowerBound]),
                            value: String(field[colon.upperBound...])))
                } else {
                    fields.append(Field(label: String(field), value: ""))
                }
            } else if inForm, !fields.isEmpty {
                // A value of several lines, from a text area.
                fields[fields.count - 1].value += "\n" + line
            } else if line == Self.formLabel {
                inForm = true
            } else if line.hasPrefix(Self.elementLabel) {
                element = String(line.dropFirst(Self.elementLabel.count))
            }
        }
        self.element = element
        self.fields = fields
    }
}

/// The page and the element of a browser approval, then the form's values
/// in a well, exactly as they would be sent.
struct BrowserAskView: View {
    let ask: BrowserAsk
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            Grid(alignment: .leading, horizontalSpacing: Space.x12, verticalSpacing: Space.x4) {
                row("Page", ask.page)
                if let element = ask.element {
                    row("Element", element)
                }
            }
            if !ask.fields.isEmpty {
                Grid(alignment: .leading, horizontalSpacing: Space.x12, verticalSpacing: 0) {
                    ForEach(Array(ask.fields.enumerated()), id: \.offset) { _, field in
                        GridRow(alignment: .firstTextBaseline) {
                            Text(field.label)
                                .foregroundStyle(theme.secondary)
                            if field.value.isEmpty {
                                Text("empty")
                                    .foregroundStyle(theme.tertiary)
                            } else {
                                Text(field.value)
                            }
                        }
                        .text(.mono)
                    }
                }
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
                .accessibilityElement(children: .combine)
                .accessibilityLabel("What the form holds")
            }
        }
        .textSelection(.enabled)
    }

    private func row(_ label: String, _ value: String) -> some View {
        GridRow(alignment: .firstTextBaseline) {
            Text(label)
                .text(.body)
                .foregroundStyle(theme.secondary)
            Text(value)
                .text(.body)
                .lineLimit(3)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
    }
}
