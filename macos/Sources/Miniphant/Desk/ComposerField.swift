import AppKit
import MphantFFI
import SwiftUI

/// The text of the composer. One native text view in every mode, so nothing
/// moves between them: in Insert mode it edits, with the user's input method;
/// in the others the desk does, and it draws the desk's cursor and selection.
struct ComposerField: NSViewRepresentable {
    let composer: DeskComposer
    /// The session it writes to; none while that is on its way.
    let session: DeskSessionRef?
    /// It has the keyboard: it is the first responder, also in Normal mode,
    /// so that pasting works, but takes keys only in Insert mode.
    let focused: Bool
    let limit: CGFloat
    let label: String
    let actions: ComposerActions
    @Environment(\.theme) private var theme

    func makeNSView(context: Context) -> ComposerScroll { ComposerScroll() }

    func updateNSView(_ view: ComposerScroll, context: Context) {
        view.text.actions = actions
        view.text.setAccessibilityLabel(label)
        view.text.show(composer, of: session, focused: focused, theme: theme)
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: ComposerScroll, context: Context
    ) -> CGSize? {
        let width = proposal.width ?? 600
        return CGSize(width: width, height: min(limit, nsView.text.height(for: width)))
    }
}

final class ComposerScroll: NSScrollView {
    let text = ComposerText()

    /// SwiftUI takes them away while a sheet covers the window, and does not always
    /// bring them back. VoiceOver and dictation find the field by them.
    override func accessibilityChildren() -> [Any]? { [text] }

    init() {
        super.init(frame: .zero)
        drawsBackground = false
        verticalScrollElasticity = .none
        documentView = text
        text.autoresizingMask = .width
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override func setFrameSize(_ size: NSSize) {
        let isSame = size == frame.size
        super.setFrameSize(size)
        text.setFrameSize(NSSize(width: size.width, height: max(size.height, text.frame.height)))
        // Being put where it was moves nothing the user has scrolled.
        if !isSame { text.reveal() }
    }
}

final class ComposerText: NSTextView, NSTextViewDelegate {
    static let pictureName = "image.png"

    var actions: ComposerActions?
    private var composer: DeskComposer?
    private var session: DeskSessionRef?
    private var theme: Theme?
    private(set) var focused = false
    /// The desk's text is being put in: that is nothing the user wrote.
    private var setting = false
    /// AppKit is in the middle of a change that the user makes.
    private var changing = false

    private let undone = UndoManager()
    /// Lays the same text out at the widths SwiftUI asks about, so that asking
    /// never changes what is on show.
    private let ruler = NSLayoutManager()
    private let ruled = NSTextContainer()

    /// The native field edits.
    private var editing: Bool { composer?.insert == true && focused }

    init() {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        let container = NSTextContainer(
            size: NSSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        ruled.lineFragmentPadding = 0
        ruler.addTextContainer(ruled)
        storage.addLayoutManager(ruler)
        super.init(frame: .zero, textContainer: container)
        isRichText = false
        allowsUndo = true
        drawsBackground = false
        isVerticallyResizable = true
        minSize = .zero
        maxSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        textContainerInset = .zero
        // Prompts are commands and code as often as prose.
        isAutomaticQuoteSubstitutionEnabled = false
        isAutomaticDashSubstitutionEnabled = false
        isAutomaticTextReplacementEnabled = false
        isAutomaticSpellingCorrectionEnabled = false
        isAutomaticLinkDetectionEnabled = false
        isAutomaticDataDetectionEnabled = false
        isContinuousSpellCheckingEnabled = false
        isGrammarCheckingEnabled = false
        delegate = self
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    // MARK: - What the desk says

    func show(
        _ next: DeskComposer, of session: DeskSessionRef?, focused: Bool, theme: Theme
    ) {
        let earlier = composer
        let wasFocused = self.focused
        let wasEditing = editing
        // The one that was on its way is there now: the same message goes on.
        let another = self.session != nil && self.session != session
        self.session = session
        composer = next
        self.focused = focused
        let dressed = self.theme != theme
        if dressed {
            self.theme = theme
            dress()
        }
        // What is typed after coming back is undone by itself.
        if wasEditing, !editing { breakUndoCoalescing() }
        isEditable = editing
        isSelectable = editing
        // In Insert mode the field knows best until the desk itself changed
        // something, and also then while an input method composes: it would lose
        // the word, and the desk hears of the whole text with it.
        let composing = editing && hasMarkedText()
        let changed =
            earlier?.draft != next.draft || earlier?.revision != next.revision
            || (!editing && string != next.text)
        if another || (changed && !composing) {
            set(next.text, cursor: Int(next.cursor))
        } else if editing, !wasEditing {
            select(Int(next.cursor))
        }
        if focused, let window, window.firstResponder !== self {
            // After SwiftUI has placed it.
            Task { [weak self] in
                guard let self, self.focused else { return }
                self.window?.makeFirstResponder(self)
            }
        }
        // Most updates are about something beside the text, which the user may
        // have scrolled.
        guard
            another || changed || dressed || focused != wasFocused
                || earlier?.cursor != next.cursor || earlier?.insert != next.insert
                || earlier?.selected != next.selected || earlier?.placeholder != next.placeholder
        else { return }
        paintCursor()
        reveal()
        needsDisplay = true
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        Task { [weak self] in
            guard let self, self.focused else { return }
            self.window?.makeFirstResponder(self)
        }
    }

    private var attributes: [NSAttributedString.Key: Any] {
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = TextStyle.chat.lineHeight
        paragraph.maximumLineHeight = TextStyle.chat.lineHeight
        return [
            .font: NSFont.systemFont(ofSize: TextStyle.chat.size),
            .foregroundColor: NSColor(theme?.ink ?? .primary),
            // Lines of one height, whatever fonts they mix, set their letters
            // at the bottom; this puts them in the middle.
            .baselineOffset: TextStyle.chat.leading / 2, .paragraphStyle: paragraph,
        ]
    }

    private func dress() {
        guard let theme else { return }
        typingAttributes = attributes
        insertionPointColor = NSColor(theme.ink)
        selectedTextAttributes = [.backgroundColor: NSColor(theme.accentSoft)]
        markedTextAttributes = [
            .underlineStyle: NSUnderlineStyle.single.rawValue,
            .foregroundColor: NSColor(theme.ink),
        ]
        textStorage?.setAttributes(
            attributes, range: NSRange(location: 0, length: string.utf16.count))
    }

    private func set(_ text: String, cursor: Int) {
        setting = true
        defer { setting = false }
        if hasMarkedText() {
            inputContext?.discardMarkedText()
            unmarkText()
        }
        if string != text {
            textStorage?.setAttributedString(
                NSAttributedString(string: text, attributes: attributes))
            // Undoing goes on in the desk.
            undone.removeAllActions()
        }
        typingAttributes = attributes
        select(cursor)
    }

    private func select(_ scalar: Int) {
        let earlier = setting
        setting = true
        setSelectedRange(NSRange(location: Self.unit(of: scalar, in: string), length: 0))
        setting = earlier
    }

    /// Scrolls to the cursor.
    func reveal() {
        guard let composer, enclosingScrollView != nil else { return }
        scrollRangeToVisible(
            editing ? selectedRange() : character(at: Int(composer.cursor)))
    }

    // MARK: - Offsets

    /// The desk counts Unicode scalars, the text view UTF-16 units.
    static func unit(of scalar: Int, in text: String) -> Int {
        text.unicodeScalars.prefix(scalar).reduce(0) { $0 + UTF16.width($1) }
    }

    static func scalar(of unit: Int, in text: String) -> Int {
        let end = String.Index(utf16Offset: min(unit, text.utf16.count), in: text)
        return text.unicodeScalars.distance(from: text.startIndex, to: end)
    }

    /// The whole character a cursor stands on, in UTF-16 units; empty at the
    /// end of a line.
    private func character(at scalar: Int) -> NSRange {
        let unit = Self.unit(of: scalar, in: string)
        let text = string as NSString
        guard unit < text.length else { return NSRange(location: text.length, length: 0) }
        let range = text.rangeOfComposedCharacterSequence(at: unit)
        return text.character(at: unit) == 10 ? NSRange(location: unit, length: 0) : range
    }

    // MARK: - What the user writes

    /// Takes what an input method composes as it stands: the message goes now.
    func finishComposing() {
        guard hasMarkedText() else { return }
        inputContext?.discardMarkedText()
        unmarkText()
        tell()
    }

    private func tell() {
        guard !setting, !changing, editing, !hasMarkedText() else { return }
        actions?.written(
            string, Self.scalar(of: NSMaxRange(selectedRange()), in: string))
    }

    /// The selection moves while the text is still being changed. Whoever hears of
    /// it then may lay out, which AppKit answers with an exception: the desk is told
    /// when the change is done.
    override func shouldChangeText(
        inRanges affectedRanges: [NSValue], replacementStrings: [String]?
    ) -> Bool {
        let changes = super.shouldChangeText(
            inRanges: affectedRanges, replacementStrings: replacementStrings)
        changing = changes
        return changes
    }

    /// Also called for what an input method composes, of which neither the
    /// delegate nor the desk hears: SwiftUI has to ask for the height again.
    override func didChangeText() {
        changing = false
        super.didChangeText()
        needsDisplay = true
        enclosingScrollView?.invalidateIntrinsicContentSize()
    }

    func textDidChange(_ notification: Notification) { tell() }

    func undoManager(for view: NSTextView) -> UndoManager? { undone }

    func textViewDidChangeSelection(_ notification: Notification) { tell() }

    override var acceptsFirstResponder: Bool { true }

    /// Outside Insert mode a key the desk did not take means nothing here,
    /// and no input method may start on it.
    override func keyDown(with event: NSEvent) {
        if editing { super.keyDown(with: event) }
    }

    override var inputContext: NSTextInputContext? { editing ? super.inputContext : nil }

    /// These mean what the desk makes of them; the view itself would insert a
    /// tab, or beep.
    override func doCommand(by selector: Selector) {
        let ignored = [
            #selector(insertTab), #selector(insertBacktab), #selector(cancelOperation),
            #selector(complete),
        ]
        if !ignored.contains(selector) { super.doCommand(by: selector) }
    }

    // MARK: - Pasting and dropping

    override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
        switch item.action {
        case #selector(paste(_:)): true
        case #selector(copy(_:)) where !editing: composer?.selected != nil
        default: super.validateUserInterfaceItem(item)
        }
    }

    /// Files and pictures go along with the message; text goes into it, in
    /// every mode, where the cursor is or in place of what is selected.
    override func paste(_ sender: Any?) { paste(from: .general) }

    func paste(from board: NSPasteboard) {
        let drops = Self.drops(on: board)
        if !drops.isEmpty {
            actions?.drop(drops)
            return
        }
        guard
            let text = board.string(forType: .string)?.replacingOccurrences(of: "\r\n", with: "\n"),
            let composer
        else { return }
        if editing {
            insertText(text, replacementRange: selectedRange())
            return
        }
        let from = composer.selected.map { Int($0.start) } ?? Int(composer.cursor)
        let to = composer.selected.map { Int($0.end) } ?? from
        let scalars = Array(composer.text.unicodeScalars)
        var whole = String.UnicodeScalarView(scalars[..<min(from, scalars.count)])
        whole.append(contentsOf: text.unicodeScalars)
        whole.append(contentsOf: scalars[min(to, scalars.count)...])
        actions?.written(String(whole), from + text.unicodeScalars.count)
    }

    override func copy(_ sender: Any?) {
        guard !editing else { return super.copy(sender) }
        guard let selected = composer?.selected else { return }
        let range = units(selected)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(
            (string as NSString).substring(with: range), forType: .string)
    }

    static func drops(on board: NSPasteboard) -> [ComposerDrop] {
        let files =
            board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            as? [URL] ?? []
        if !files.isEmpty { return files.map(ComposerDrop.file) }
        // Text copied from a web page may bring a picture of itself.
        guard board.string(forType: .string) == nil,
            let data = board.data(forType: .png) ?? board.data(forType: .tiff), let png = png(data)
        else { return [] }
        return [.data(png, name: pictureName)]
    }

    nonisolated static func png(_ data: Data) -> Data? {
        if data.starts(with: [0x89, 0x50, 0x4E, 0x47]) { return data }
        return NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:])
    }

    /// Files are for the composer around it, which takes them everywhere.
    override var acceptableDragTypes: [NSPasteboard.PasteboardType] {
        isEditable ? [.string] : []
    }

    // MARK: - The mouse

    override func mouseDown(with event: NSEvent) {
        if editing {
            super.mouseDown(with: event)
        } else {
            actions?.compose(scalar(at: event), event.modifierFlags.contains(.shift))
        }
    }

    override func mouseDragged(with event: NSEvent) {
        if editing {
            super.mouseDragged(with: event)
        } else {
            actions?.compose(scalar(at: event), true)
        }
    }

    private func scalar(at event: NSEvent) -> Int {
        guard let layoutManager, let textContainer, !string.isEmpty else { return 0 }
        let point = convert(event.locationInWindow, from: nil)
        let glyph = layoutManager.glyphIndex(for: point, in: textContainer)
        return Self.scalar(of: layoutManager.characterIndexForGlyph(at: glyph), in: string)
    }

    // MARK: - Drawing

    func height(for width: CGFloat) -> CGFloat {
        ruled.size = NSSize(width: width, height: .greatestFiniteMagnitude)
        ruler.ensureLayout(for: ruled)
        let lines = ruler.usedRect(for: ruled).union(ruler.extraLineFragmentRect)
        return max(TextStyle.chat.lineHeight, ceil(lines.maxY))
    }

    private func units(_ span: DeskSpan) -> NSRange {
        let from = Self.unit(of: Int(span.start), in: string)
        return NSRange(
            location: from, length: Self.unit(of: Int(span.end), in: string) - from)
    }

    /// The letter under the block cursor takes the colour of the panel.
    private func paintCursor() {
        guard let layoutManager, let theme, let composer else { return }
        layoutManager.removeTemporaryAttribute(
            .foregroundColor,
            forCharacterRange: NSRange(location: 0, length: string.utf16.count))
        let letter = character(at: Int(composer.cursor))
        if focused, !composer.insert, letter.length > 0 {
            layoutManager.addTemporaryAttribute(
                .foregroundColor, value: NSColor(theme.raised), forCharacterRange: letter)
        }
    }

    private var cursorBox: NSRect? {
        guard let composer, !composer.insert, let layoutManager, let textContainer else {
            return nil
        }
        let letter = character(at: Int(composer.cursor))
        let blank: CGFloat = 8
        var box: NSRect
        if letter.length > 0 {
            let glyphs = layoutManager.glyphRange(
                forCharacterRange: letter, actualCharacterRange: nil)
            box = layoutManager.boundingRect(forGlyphRange: glyphs, in: textContainer)
        } else if letter.location < string.utf16.count {
            // On the end of a line that is not the last.
            let glyph = layoutManager.glyphIndexForCharacter(at: letter.location)
            let line = layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            box = NSRect(
                x: layoutManager.location(forGlyphAt: glyph).x, y: line.minY, width: blank,
                height: line.height)
        } else if string.isEmpty || string.hasSuffix("\n") {
            let line = layoutManager.extraLineFragmentRect
            box = NSRect(
                x: 0, y: line.minY, width: blank, height: TextStyle.chat.lineHeight)
        } else {
            let last = layoutManager.boundingRect(
                forGlyphRange: NSRange(location: layoutManager.numberOfGlyphs - 1, length: 1),
                in: textContainer)
            box = NSRect(x: last.maxX, y: last.minY, width: blank, height: last.height)
        }
        box.size.width = max(box.width, 4)
        return box.insetBy(dx: 0, dy: 1)
    }

    /// The desk's selection and its block cursor, under the text.
    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard let theme, let composer else { return }
        if !editing, let selected = composer.selected, let layoutManager, let textContainer {
            NSColor(theme.accentSoft).setFill()
            let glyphs = layoutManager.glyphRange(
                forCharacterRange: units(selected), actualCharacterRange: nil)
            layoutManager.enumerateEnclosingRects(
                forGlyphRange: glyphs, withinSelectedGlyphRange: glyphs, in: textContainer
            ) { rect, _ in rect.fill() }
        }
        if let cursor = cursorBox {
            NSColor(theme.ink).set()
            if focused { cursor.fill() } else { cursor.insetBy(dx: 0.5, dy: 0.5).frame() }
        }
    }

    override func draw(_ dirty: NSRect) {
        super.draw(dirty)
        if string.isEmpty, !hasMarkedText(), let theme, let composer {
            var quiet = attributes
            quiet[.foregroundColor] = NSColor(theme.tertiary)
            NSAttributedString(string: composer.placeholder, attributes: quiet).draw(
                with: NSRect(
                    x: cursorBox.map { $0.maxX + 2 } ?? 0, y: 0, width: bounds.width,
                    height: TextStyle.chat.lineHeight),
                options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        }
    }
}
