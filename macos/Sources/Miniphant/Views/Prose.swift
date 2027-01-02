import AppKit
import HubSession
import SwiftUI

/// A text of a conversation: which message or step it is of, and the how
/// manieth it is there. They go up in the order one reads them.
struct TalkPart: Hashable, Comparable {
    let seq: UInt64
    let index: Int

    static func < (one: Self, other: Self) -> Bool {
        (one.seq, one.index) < (other.seq, other.index)
    }
}

/// A character of a conversation, in UTF-16 units of its part.
struct TalkPlace: Comparable {
    var part: TalkPart
    var at: Int

    static func < (one: Self, other: Self) -> Bool {
        one.part == other.part ? one.at < other.at : one.part < other.part
    }
}

/// A part as it is copied when it is not drawn, and what stands before it.
struct TalkText {
    let part: TalkPart
    /// Between it and the one before.
    var gap = "\n\n"
    /// `• ` or `1. ` of the item it begins.
    var mark = ""
    let text: () -> NSAttributedString
}

extension NSAttributedString.Key {
    /// What an attachment is copied as.
    static let source = Self("miniphant.source")
}

extension NSAttributedString {
    /// What is copied of a range: a formula as its source.
    func copied(_ range: NSRange) -> String {
        let range = NSIntersectionRange(range, NSRange(location: 0, length: length))
        var text = ""
        enumerateAttribute(.source, in: range) { source, part, _ in
            text += source as? String ?? (string as NSString).substring(with: part)
        }
        return text
    }
}

/// What the pointer selects in a conversation, from any text of it to any
/// other. SwiftUI's own selection ends with each `Text`, and is lost now and
/// then as a conversation is drawn anew.
@MainActor
final class TalkSelection {
    /// By how much a drag selects: two clicks take words, three whole texts.
    enum Unit { case character, word, all }

    /// All texts of the conversation, for what is not drawn.
    var texts: () -> [TalkText] = { [] }
    /// The user let go: this is selected, up to that message or step.
    var onSelect: (_ text: String, _ seq: UInt64) -> Void = { _, _ in }
    /// A click that selected nothing.
    var onClick: (UInt64) -> Void = { _ in }
    var onQuote: () -> Void = {}
    /// Scrolls the conversation while a drag is beyond its edge.
    weak var scroll: ConversationScroll?

    private(set) var range: ClosedRange<TalkPlace>?
    /// The button that selected something went up just now: that is no click on
    /// what is under the texts.
    var hasJustSelected: Bool { isTracking || range != nil && ended.timeIntervalSinceNow > -0.3 }
    private var ended = Date.distantPast
    /// What the drag began with: a character, a word or a text.
    private var anchor: ClosedRange<TalkPlace>?
    private let views = NSHashTable<ProseView>.weakObjects()

    fileprivate func add(_ view: ProseView) { views.add(view) }

    func clear() {
        anchor = nil
        set(nil)
    }

    private func set(_ range: ClosedRange<TalkPlace>?) {
        guard range != self.range else { return }
        self.range = range
        holdStill()
        for view in views.allObjects { view.showSelection() }
    }

    /// Nothing moves under the button either, while it is down.
    private func holdStill() { scroll?.stays = range != nil || isTracking }

    /// The part of a text that is selected.
    func selected(in part: TalkPart, length: Int) -> NSRange? {
        guard let range, range.lowerBound.part <= part, part <= range.upperBound.part
        else { return nil }
        let from = range.lowerBound.part == part ? min(range.lowerBound.at, length) : 0
        let to = range.upperBound.part == part ? min(range.upperBound.at, length) : length
        return from < to ? NSRange(location: from, length: to - from) : nil
    }

    /// All that is selected, as plain text.
    var text: String {
        guard let range else { return "" }
        let drawn = Dictionary(
            views.allObjects.compactMap { view in
                view.window == nil ? nil : view.part.map { ($0, view) }
            }, uniquingKeysWith: { $1 })
        var all = ""
        for text in texts() where range.lowerBound.part <= text.part {
            guard text.part <= range.upperBound.part else { break }
            let styled = drawn[text.part]?.styled ?? text.text()
            guard let selected = selected(in: text.part, length: styled.length) else { continue }
            if !all.isEmpty { all += text.gap }
            // One word of an item is that word alone.
            if selected.location == 0, range.lowerBound.part != range.upperBound.part {
                all += text.mark
            }
            all += styled.copied(selected)
        }
        return all
    }

    // MARK: - The pointer

    /// A drag: where the button went down, and on what.
    private struct Drag {
        /// None beside the texts.
        weak var view: ProseView?
        let part: TalkPart
        let down: CGPoint
        let unit: Unit
        var last: CGPoint
        var moved = false
    }

    private var drag: Drag?
    /// Where the pointer went down that drags over the conversation now, on a
    /// text or beside one.
    private var swept: CGPoint?
    /// Scrolls on while the pointer rests beyond the edge.
    private var timer: Timer?
    /// Follows the pointer where the text it went down on is drawn no more.
    private var monitor: Any?
    var isTracking: Bool { drag != nil }

    /// The button goes down on a text.
    fileprivate func begin(_ event: NSEvent, in view: ProseView) {
        guard let part = view.part else { return }
        stop()
        let down = event.locationInWindow
        let unit: Unit =
            switch event.clickCount {
            case ...1: .character
            case 2: .word
            default: .all
            }
        drag = Drag(view: view, part: part, down: down, unit: unit, last: down)
        if event.modifierFlags.contains(.shift), let range {
            anchor = anchor ?? range
            extend(to: TalkPlace(part: part, at: view.index(at: down)), in: view, by: .character)
        } else {
            set(nil)
            let start = view.unit(unit, at: down)
            anchor = start
            if unit != .character { set(start) }
        }
    }

    /// The pointer drags from a point where there is no text: it selects from
    /// the place next to it on. Told again and again as it moves.
    func sweep(from start: CGPoint, to point: CGPoint) {
        if drag == nil, swept != start, let (view, at) = nearest(to: start), let part = view.part {
            drag = Drag(part: part, down: start, unit: .character, last: start)
            if NSEvent.modifierFlags.contains(.shift), let range {
                anchor = anchor ?? range
            } else {
                set(nil)
                let place = TalkPlace(part: part, at: at)
                anchor = place...place
            }
        }
        swept = start
        if drag?.view == nil, drag?.down == start { move(to: point) }
    }

    /// The button that dragged there goes up, or the drag is over otherwise.
    func endSweep() {
        if let swept, drag?.view == nil, drag?.down == swept { end() }
        swept = nil
    }

    /// The conversation is gone.
    func leave() {
        stop()
        clear()
    }

    fileprivate func move(to point: CGPoint) {
        guard let from = drag?.down else { return }
        drag?.last = point
        // A hand that trembles does not select.
        if hypot(point.x - from.x, point.y - from.y) >= 3 { drag?.moved = true }
        guard drag?.moved == true else { return }
        if timer == nil {
            let timer = Timer(timeInterval: 0.04, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self, let last = self.drag?.last else { return }
                    if self.scroll?.follow(last) == true { self.extendToPointer() }
                }
            }
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
        extendToPointer()
    }

    private func extendToPointer() {
        guard let drag, let (view, at) = nearest(to: drag.last), let part = view.part
        else { return }
        extend(to: TalkPlace(part: part, at: at), in: view, by: drag.unit)
    }

    /// The button goes up.
    fileprivate func end() {
        guard let drag else { return }
        stop()
        ended = Date()
        let text = text
        if text.isEmpty {
            clear()
            if drag.view?.act(at: drag.down) != true { onClick(drag.part.seq) }
        } else {
            tell(text)
        }
        holdStill()
    }

    private func stop() {
        drag = nil
        timer?.invalidate()
        timer = nil
        monitor.map(NSEvent.removeMonitor)
        monitor = nil
    }

    /// A text is no longer drawn: what the pointer does is not told to it.
    fileprivate func left(_ view: ProseView) {
        guard drag?.view === view, monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDragged, .leftMouseUp]) {
            [weak self] event in
            let (type, point) = (event.type, event.locationInWindow)
            MainActor.assumeIsolated {
                if type == .leftMouseUp { self?.end() } else { self?.move(to: point) }
            }
            return event
        }
    }

    private func tell(_ text: String) {
        if let range, !text.isEmpty { onSelect(text, range.upperBound.part.seq) }
    }

    private func extend(to place: TalkPlace, in view: ProseView, by unit: Unit) {
        guard let anchor else { return }
        let here = view.unit(unit, around: place.at)
        set(
            min(anchor.lowerBound, here.lowerBound)...max(anchor.upperBound, here.upperBound))
    }

    /// The text that a point in the window is in or next to, and where in it.
    private func nearest(to point: CGPoint) -> (ProseView, Int)? {
        let found = views.allObjects.compactMap {
            view -> (view: ProseView, away: CGSize)? in
            guard view.window != nil, view.part != nil else { return nil }
            let frame = view.convert(view.bounds, to: nil)
            func away(_ at: CGFloat, _ from: CGFloat, _ to: CGFloat) -> CGFloat {
                max(from - at, at - to, 0)
            }
            return (
                view,
                CGSize(
                    width: away(point.x, frame.minX, frame.maxX),
                    height: away(point.y, frame.minY, frame.maxY))
            )
        }
        .min { ($0.away.height, $0.away.width) < ($1.away.height, $1.away.width) }
        return found.map { ($0.view, $0.view.index(at: point)) }
    }

    /// A click of the other button selects the word it is on, unless what is
    /// there is selected already.
    fileprivate func selectForMenu(_ event: NSEvent, in view: ProseView) {
        guard let part = view.part else { return }
        let at = view.index(at: event.locationInWindow)
        if let selected = selected(in: part, length: view.styled.length),
            selected.location <= at, at <= NSMaxRange(selected)
        {
            return
        }
        let word = view.unit(.word, at: event.locationInWindow)
        anchor = word
        set(word)
        tell(text)
    }
}

private struct TalkSelectionKey: EnvironmentKey {
    static let defaultValue: TalkSelection? = nil
}

private struct TalkSeqKey: EnvironmentKey {
    static let defaultValue: UInt64? = nil
}

extension EnvironmentValues {
    /// What is selected in the conversation a text is of.
    var talkSelection: TalkSelection? {
        get { self[TalkSelectionKey.self] }
        set { self[TalkSelectionKey.self] = newValue }
    }

    /// The message or step a text is of.
    var talkSeq: UInt64? {
        get { self[TalkSeqKey.self] }
        set { self[TalkSeqKey.self] = newValue }
    }
}

/// A text of a conversation, that one can select in from any other to any
/// other, set as SwiftUI sets its own.
struct Prose: View {
    /// All that the text and its look come from.
    struct Key: Equatable {
        enum Content: Equatable {
            /// With inline markup, and formulas on its baseline.
            case inline(String, formulas: ArraySlice<Markdown.Formula>)
            /// As it is.
            case plain(String, danger: Bool = false)
            /// In the terminals' font; the lines of a patch in their colours.
            case code(String, patch: Bool = false)
        }

        let content: Content
        var size = TextStyle.chat.size
        var heavy = false
        var quiet = false
        var alignment = NSTextAlignment.natural
        /// As wide as there is room, so that one can begin beside its lines and
        /// between them.
        var fills = false
        var heading = false
        /// It stands behind a picture of it, and shows only that it is selected.
        var hidden = false
    }

    let key: Key
    /// The how manieth it is of its message.
    var index = 0
    @ViewState private var baseline = Baseline()

    /// Where the first line stands, which SwiftUI does not ask a platform view
    /// for: written as it is measured, read as it is placed.
    fileprivate final class Baseline: @unchecked Sendable {
        var first: CGFloat = 0
    }

    var body: some View {
        Platform(key: key, index: index, baseline: baseline)
            .alignmentGuide(.firstTextBaseline) { [baseline] _ in baseline.first }
            .padding(.vertical, key.fills ? -ProseView.reach : 0)
    }

    private struct Platform: NSViewRepresentable {
        let key: Key
        let index: Int
        let baseline: Baseline
        @Environment(\.theme) private var theme
        @Environment(\.displayScale) private var scale
        @Environment(\.appLanguage) private var lang
        @Environment(\.openURL) private var openURL
        @Environment(\.talkSelection) private var selection
        @Environment(\.talkSeq) private var seq

        func makeNSView(context: Context) -> ProseView { ProseView() }

        func updateNSView(_ view: ProseView, context: Context) {
            view.open = { openURL($0) }
            view.lang = lang
            view.show(key, theme: theme, scale: scale)
            view.belongs(to: selection, as: seq.map { TalkPart(seq: $0, index: index) })
        }

        func sizeThatFits(
            _ proposal: ProposedViewSize, nsView: ProseView, context: Context
        ) -> CGSize? {
            let size = nsView.size(width: proposal.width ?? .infinity)
            baseline.first = nsView.firstBaseline
            return size
        }
    }
}

/// Draws a `Prose`. It never has the keyboard: what is selected is the
/// conversation's, and the desk knows of it.
final class ProseView: NSView {
    /// How far beyond its lines a text that fills takes the pointer: half of
    /// what lies between two paragraphs.
    static let reach = Space.x4

    private(set) var part: TalkPart?
    var open: (URL) -> Void = { _ in }
    var lang = AppLanguage.ResolvedLanguage.en

    private weak var selection: TalkSelection?
    private var key: Prose.Key?
    private var theme = Theme.light
    private var scale: CGFloat = 0
    private var selected: NSRange?
    private var sizes: [CGFloat: CGSize] = [:]
    private var inset: CGFloat = 0
    private let storage = NSTextStorage()
    private let layout = NSLayoutManager()
    private let container = NSTextContainer(size: .zero)

    var styled: NSAttributedString { storage }

    init() {
        super.init(frame: .zero)
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override var isFlipped: Bool { true }

    // MARK: - What it shows

    func show(_ key: Prose.Key, theme: Theme, scale: CGFloat) {
        guard self.key != key || self.theme != theme || self.scale != scale else { return }
        self.key = key
        self.theme = theme
        self.scale = scale
        let (text, leading) = Self.styled(key, theme: theme, scale: scale)
        inset = leading / 2 + (key.fills ? Self.reach : 0)
        storage.setAttributedString(text)
        sizes = [:]
        toolTip =
            text.length > 0 && hasFormula
            ? lang.t("Click to copy the formula", "クリックで数式をコピー") : nil
        window?.invalidateCursorRects(for: self)
        needsDisplay = true
        showSelection()
    }

    func belongs(to selection: TalkSelection?, as part: TalkPart?) {
        self.part = part
        if self.selection !== selection {
            self.selection = selection
            selection?.add(self)
        }
        showSelection()
    }

    func showSelection() {
        let now = part.flatMap { selection?.selected(in: $0, length: storage.length) }
        guard now != selected else { return }
        selected = now
        needsDisplay = true
    }

    private var hasFormula: Bool {
        guard case .inline(let text, _) = key?.content else { return false }
        return Markdown.hasFormula(text)
    }

    /// The text of a key as it is drawn, and what its line height adds to that of
    /// its font.
    static func styled(
        _ key: Prose.Key, theme: Theme, scale: CGFloat
    ) -> (NSAttributedString, leading: CGFloat) {
        let result = NSMutableAttributedString()
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = key.alignment
        paragraph.lineSpacing = TextStyle.chat.leading
        let color = NSColor(key.quiet ? theme.secondary : theme.ink)
        switch key.content {
        case .plain(let text, let danger):
            result.append(
                NSAttributedString(
                    string: text,
                    attributes: [
                        .font: NSFont.systemFont(ofSize: key.size),
                        .foregroundColor: danger ? NSColor(theme.danger) : color,
                    ]))
        case .code(let text, let patch):
            let font = theme.mono.font()
            paragraph.lineSpacing = max(
                0, theme.mono.lineHeight - ceil(font.ascender - font.descender))
            let plain: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
            guard patch else {
                result.append(NSAttributedString(string: text, attributes: plain))
                // A server says in its output where it is.
                for page in pagesNamed(in: text, code: false) {
                    let start = text.index(text.startIndex, offsetBy: page.range.lowerBound)
                    let end = text.index(start, offsetBy: page.range.count)
                    result.addAttributes(
                        look(of: page.link, in: theme), range: NSRange(start..<end, in: text))
                }
                break
            }
            for (index, line) in text.split(separator: "\n", omittingEmptySubsequences: false)
                .enumerated()
            {
                var attributes = plain
                // The names of the file before and after say what the step's row does.
                let quiet = line.hasPrefix("--- ") || line.hasPrefix("+++ ")
                switch quiet ? "@" : line.first {
                case "+": attributes[.foregroundColor] = NSColor(theme.added)
                case "-", "−": attributes[.foregroundColor] = NSColor(theme.removed)
                case "@": attributes[.foregroundColor] = NSColor(theme.tertiary)
                default: break
                }
                result.append(
                    NSAttributedString(
                        string: index == 0 ? String(line) : "\n" + line, attributes: attributes))
            }
        case .inline(let text, let formulas):
            let inline = Markdown.inline(text)
            let parts =
                Markdown.hasFormula(text)
                ? Markdown.parts(inline, formulas: formulas) : [.text(inline)]
            for part in parts {
                switch part {
                case .text(let text): add(text, of: key, color: color, theme: theme, to: result)
                case .formula(let formula):
                    result.append(drawn(formula, of: key, color: color, theme: theme, scale: scale))
                }
            }
        }
        result.addAttribute(
            .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: result.length))
        return (result, paragraph.lineSpacing)
    }

    private static func add(
        _ text: AttributedString, of key: Prose.Key, color: NSColor, theme: Theme,
        to result: NSMutableAttributedString
    ) {
        let font = NSFont.systemFont(ofSize: key.size, weight: key.heavy ? .semibold : .regular)
        for run in text.runs {
            var attributes: [NSAttributedString.Key: Any] = [.foregroundColor: color]
            let intent = run.inlinePresentationIntent ?? []
            var traits: NSFontTraitMask = []
            if intent.contains(.stronglyEmphasized) { traits.insert(.boldFontMask) }
            if intent.contains(.emphasized) { traits.insert(.italicFontMask) }
            attributes[.font] =
                traits.isEmpty ? font : NSFontManager.shared.convert(font, toHaveTrait: traits)
            // Inline code on a fill, links underlined in the accent.
            if intent.contains(.code) {
                attributes[.font] = theme.mono.sized((key.size - 1.5).rounded(.down)).font()
                attributes[.backgroundColor] = NSColor(theme.fill)
            }
            if intent.contains(.strikethrough) {
                attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let link = run.link {
                attributes.merge(look(of: link, in: theme)) { $1 }
            }
            result.append(
                NSAttributedString(
                    string: String(text[run.range].characters), attributes: attributes))
        }
    }

    private static func look(
        of link: URL, in theme: Theme
    ) -> [NSAttributedString.Key: Any] {
        [
            .link: link, .foregroundColor: NSColor(theme.accent),
            .underlineStyle: NSUnderlineStyle.single.rawValue,
        ]
    }

    private static func drawn(
        _ formula: Markdown.Formula, of key: Prose.Key, color: NSColor, theme: Theme,
        scale: CGFloat
    ) -> NSAttributedString {
        guard
            let cell = FormulaCell(
                formula, size: key.size, color: key.quiet ? theme.secondary : theme.ink,
                scale: scale)
        else {
            return NSAttributedString(
                string: formula.source,
                attributes: [
                    .font: theme.mono.sized((key.size - 1.5).rounded(.down)).font(),
                    .foregroundColor: color, .backgroundColor: NSColor(theme.fill),
                ])
        }
        let attachment = NSTextAttachment()
        attachment.attachmentCell = cell
        let result = NSMutableAttributedString(attachment: attachment)
        result.addAttribute(
            .source, value: formula.source, range: NSRange(location: 0, length: result.length))
        return result
    }

    // MARK: - Its layout

    func size(width: CGFloat) -> CGSize {
        let width = width.isFinite ? max(1, width) : 100_000
        // As large as the picture before it.
        if key?.hidden == true { return CGSize(width: width, height: 0) }
        if let known = sizes[width] { return known }
        lay(out: width)
        let used = layout.usedRect(for: container)
        let size = CGSize(
            width: key?.fills == true && width < 100_000 ? width : ceil(used.width),
            height: ceil(used.height) + inset * 2)
        sizes[width] = size
        return size
    }

    /// From the top, where nothing is added for the pointer.
    var firstBaseline: CGFloat {
        guard layout.numberOfGlyphs > 0 else { return 0 }
        return inset + layout.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).minY
            + layout.location(forGlyphAt: 0).y
    }

    private func lay(out width: CGFloat) {
        if container.size.width != width {
            container.size = NSSize(width: width, height: .greatestFiniteMagnitude)
        }
        layout.ensureLayout(for: container)
    }

    /// For what is drawn and pointed at: it may have been measured for other
    /// widths since.
    private func layOut() { lay(out: max(1, bounds.width)) }

    override func setFrameSize(_ size: NSSize) {
        let changed = size != frame.size
        super.setFrameSize(size)
        guard changed else { return }
        needsDisplay = true
        window?.invalidateCursorRects(for: self)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        key?.hidden == true ? nil : super.hitTest(point)
    }

    override func draw(_ dirty: NSRect) {
        if key?.hidden == true {
            guard selected != nil else { return }
            NSColor(theme.accentSoft).setFill()
            return bounds.fill()
        }
        layOut()
        let origin = CGPoint(x: 0, y: inset)
        let glyphs = layout.glyphRange(
            forBoundingRect: dirty.offsetBy(dx: 0, dy: -inset), in: container)
        layout.drawBackground(forGlyphRange: glyphs, at: origin)
        if let selected {
            NSColor(theme.accentSoft).setFill()
            for rect in rects(of: selected) { rect.fill(using: .sourceOver) }
        }
        layout.drawGlyphs(forGlyphRange: glyphs, at: origin)
    }

    /// Where some of it is, line by line.
    func frames(of range: NSRange) -> [CGRect] {
        layOut()
        return rects(of: range)
    }

    private func rects(of range: NSRange) -> [CGRect] {
        let glyphs = layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        var rects: [CGRect] = []
        layout.enumerateEnclosingRects(
            forGlyphRange: glyphs, withinSelectedGlyphRange: glyphs, in: container
        ) { [inset] rect, _ in rects.append(rect.offsetBy(dx: 0, dy: inset)) }
        return rects
    }

    // MARK: - The pointer

    /// The character a point in the window is before.
    func index(at point: CGPoint) -> Int {
        layOut()
        let at = convert(point, from: nil)
        if key?.hidden == true { return at.y < bounds.midY ? 0 : storage.length }
        let used = layout.usedRect(for: container)
        if at.y < inset + used.minY { return 0 }
        if at.y > inset + used.maxY { return storage.length }
        var fraction: CGFloat = 0
        let index = layout.characterIndex(
            for: CGPoint(x: at.x, y: at.y - inset), in: container,
            fractionOfDistanceBetweenInsertionPoints: &fraction)
        guard index < storage.length else { return storage.length }
        let whole = (storage.string as NSString).rangeOfComposedCharacterSequence(at: index)
        guard fraction > 0.5 else { return whole.location }
        // Beside a line that ends with a break one is before that.
        let isBreak = (storage.string as NSString).character(at: index) == 10
        return isBreak ? whole.location : NSMaxRange(whole)
    }

    /// The character a point in the window is on, if it is on one.
    private func character(at point: CGPoint) -> Int? {
        layOut()
        let at = convert(point, from: nil).applying(.init(translationX: 0, y: -inset))
        guard layout.numberOfGlyphs > 0 else { return nil }
        let glyph = layout.glyphIndex(for: at, in: container)
        let rect = layout.boundingRect(
            forGlyphRange: NSRange(location: glyph, length: 1), in: container)
        return rect.contains(at) ? layout.characterIndexForGlyph(at: glyph) : nil
    }

    fileprivate func unit(
        _ unit: TalkSelection.Unit, at point: CGPoint
    ) -> ClosedRange<TalkPlace> {
        let on = unit == .word ? character(at: point) : nil
        return self.unit(unit, around: on ?? index(at: point))
    }

    fileprivate func unit(
        _ unit: TalkSelection.Unit, around index: Int
    ) -> ClosedRange<TalkPlace> {
        let range: NSRange =
            switch unit {
            case .word where storage.length > 0:
                storage.doubleClick(at: min(index, storage.length - 1))
            case .all: NSRange(location: 0, length: storage.length)
            default: NSRange(location: index, length: 0)
            }
        let part = part ?? TalkPart(seq: 0, index: 0)
        return TalkPlace(
            part: part, at: range.location)...TalkPlace(
                part: part, at: NSMaxRange(range))
    }

    /// Follows a link or copies a formula, if one is there.
    fileprivate func act(at point: CGPoint) -> Bool {
        guard let index = character(at: point) else { return false }
        if let link = storage.attribute(.link, at: index, effectiveRange: nil) as? URL {
            open(link)
            return true
        }
        guard let source = storage.attribute(.source, at: index, effectiveRange: nil) as? String
        else { return false }
        Clipboard.put(source)
        sayCopied(over: index)
        return true
    }

    private func sayCopied(over index: Int) {
        let rect = rects(of: NSRange(location: index, length: 1)).first ?? bounds
        let text = lang.t("Copied", "コピーしました")
        let note = NSHostingView(rootView: Themed { CopiedNote(text: text) })
        note.setFrameSize(note.fittingSize)
        note.setFrameOrigin(
            CGPoint(
                x: max(0, min(rect.midX - note.frame.width / 2, bounds.width - note.frame.width)),
                y: rect.midY - note.frame.height / 2))
        addSubview(note)
        Task {
            try? await Task.sleep(for: .seconds(1))
            note.removeFromSuperview()
        }
    }

    /// Selecting in a window behind others begins with the click that brings
    /// it to the front, as in any text.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }

    override func mouseDown(with event: NSEvent) {
        guard let selection, part != nil else {
            if !act(at: event.locationInWindow) { super.mouseDown(with: event) }
            return
        }
        if event.modifierFlags.contains(.control) {
            super.mouseDown(with: event)
        } else {
            selection.begin(event, in: self)
        }
    }

    override func mouseDragged(with event: NSEvent) {
        selection?.move(to: event.locationInWindow)
    }

    override func mouseUp(with event: NSEvent) { selection?.end() }

    override func viewWillMove(toWindow window: NSWindow?) {
        super.viewWillMove(toWindow: window)
        if window == nil { selection?.left(self) }
    }

    override func resetCursorRects() {
        guard key?.hidden != true else { return }
        layOut()
        var links: [CGRect] = []
        storage.enumerateAttribute(
            .link, in: NSRange(location: 0, length: storage.length)
        ) { link, range, _ in if link != nil { links += rects(of: range) } }
        for link in links { addCursorRect(link, cursor: .pointingHand) }
        guard part != nil else { return }
        // The rest of it, line by line: two of them on one place show either.
        var top: CGFloat = 0
        for link in links.sorted(by: { ($0.minY, $0.minX) < ($1.minY, $1.minX) })
        where link.minY >= top {
            let row = links.filter { $0.minY < link.maxY && $0.maxY > link.minY }
                .sorted { $0.minX < $1.minX }
            let bottom = row.map(\.maxY).max() ?? link.maxY
            addCursorRect(
                CGRect(x: 0, y: top, width: bounds.width, height: link.minY - top), cursor: .iBeam)
            var left: CGFloat = 0
            for one in row {
                if one.minX > left {
                    addCursorRect(
                        CGRect(
                            x: left, y: link.minY, width: one.minX - left,
                            height: bottom - link.minY),
                        cursor: .iBeam)
                }
                left = max(left, one.maxX)
            }
            addCursorRect(
                CGRect(
                    x: left, y: link.minY, width: max(0, bounds.width - left),
                    height: bottom - link.minY), cursor: .iBeam)
            top = bottom
        }
        addCursorRect(
            CGRect(x: 0, y: top, width: bounds.width, height: max(0, bounds.height - top)),
            cursor: .iBeam)
    }

    // MARK: - The menu

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let selection, part != nil else { return super.menu(for: event) }
        selection.selectForMenu(event, in: self)
        let text = selection.text
        guard !text.isEmpty else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, _ act: @escaping () -> Void) {
            menu.addItem(ActItem(title, act))
        }
        if let selected, !text.contains("\n"), text.count <= 60 {
            let words = text.count > 24 ? text.prefix(24) + "…" : text
            add(lang.t("Look Up “\(words)”", "“\(words)”を調べる")) { [weak self] in
                self?.lookUp(selected)
            }
            menu.addItem(.separator())
        }
        add(lang.t("Copy", "コピー")) { Clipboard.put(text) }
        add(lang.t("Quote to the agent", "エージェントに引用")) { selection.onQuote() }
        menu.addItem(.separator())
        menu.addItem(NSSharingServicePicker(items: [text]).standardShareMenuItem)
        return menu
    }

    private func lookUp(_ range: NSRange) {
        layOut()
        let glyph = layout.glyphIndexForCharacter(at: range.location)
        let line = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let at = layout.location(forGlyphAt: glyph)
        showDefinition(
            for: storage.attributedSubstring(from: range),
            at: CGPoint(x: line.minX + at.x, y: line.minY + at.y + inset))
    }

    // MARK: - For VoiceOver

    override func isAccessibilityElement() -> Bool { key?.hidden != true }

    override func accessibilityRole() -> NSAccessibility.Role? {
        key?.heading == true ? NSAccessibility.Role(rawValue: "AXHeading") : .staticText
    }

    private var spoken: String { storage.copied(NSRange(location: 0, length: storage.length)) }

    override func accessibilityValue() -> Any? { spoken }

    override func accessibilityLabel() -> String? { key?.heading == true ? spoken : nil }

    override func accessibilitySelectedText() -> String? { selected.map(storage.copied) }

    /// AppKit does not keep them.
    private var links: [LinkElement] = []

    override func accessibilityChildren() -> [Any]? {
        links = []
        layOut()
        storage.enumerateAttribute(
            .link, in: NSRange(location: 0, length: storage.length)
        ) { link, range, _ in
            guard let url = link as? URL, let rect = rects(of: range).first else { return }
            let element = LinkElement { [weak self] in self?.open(url) }
            element.setAccessibilityParent(self)
            element.setAccessibilityRole(.link)
            element.setAccessibilityEnabled(true)
            element.setAccessibilityLabel((storage.string as NSString).substring(with: range))
            // From below, as AppKit counts there.
            element.setAccessibilityFrameInParentSpace(
                CGRect(
                    x: rect.minX, y: bounds.height - rect.maxY, width: rect.width,
                    height: rect.height))
            links.append(element)
        }
        return links
    }

    private final class LinkElement: NSAccessibilityElement {
        private let act: () -> Void
        init(_ act: @escaping () -> Void) {
            self.act = act
            super.init()
        }
        override func accessibilityPerformPress() -> Bool {
            act()
            return true
        }
    }
}

/// An item of a menu that does something by itself.
private final class ActItem: NSMenuItem {
    private let act: () -> Void

    init(_ title: String, _ act: @escaping () -> Void) {
        self.act = act
        super.init(title: title, action: #selector(run), keyEquivalent: "")
        target = self
    }

    @available(*, unavailable)
    required init(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    @objc private func run() { act() }
}
