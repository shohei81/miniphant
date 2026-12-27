import AppKit
import SwiftUI

/// The native field a picker's query, a search or a new name is typed in, so
/// that input methods, the clipboard and dictation work as everywhere. It
/// takes the keyboard when it appears. Keys the desk consumes never reach it.
struct DeskField: NSViewRepresentable {
    /// What the field has to say. Set whenever it differs, unless an input
    /// method is composing.
    let text: String
    /// The field only starts with `text`; from then on it knows best.
    var startsOnly = false
    /// How `text` may go on, in quiet letters behind it.
    var ghost = ""
    var placeholder = ""
    var style = TextStyle.chat
    /// The terminals' font instead, for a line of commands.
    var mono: MonoFont?
    let label: String
    /// Not told while an input method composes: half a word finds nothing.
    let onType: (String) -> Void
    @Environment(\.theme) private var theme

    /// Whether an input method composes in whatever has the keyboard. Its
    /// keys are its own then.
    @MainActor
    static func isComposing(in window: NSWindow?) -> Bool {
        (window?.firstResponder as? NSTextInputClient)?.hasMarkedText() ?? false
    }

    func makeNSView(context: Context) -> DeskFieldView {
        let view = DeskFieldView(font: mono?.font() ?? .systemFont(ofSize: style.size))
        view.field.stringValue = text
        return view
    }

    func updateNSView(_ view: DeskFieldView, context: Context) {
        view.onType = onType
        view.field.setAccessibilityLabel(label)
        view.field.textColor = NSColor(theme.ink)
        view.caret = NSColor(theme.ink)
        view.quiet = NSColor(theme.tertiary)
        view.placeholder = placeholder
        view.ghost = ghost
        if !startsOnly { view.set(text) }
        view.needsDisplay = true
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize, nsView: DeskFieldView, context: Context
    ) -> CGSize? {
        CGSize(width: proposal.width ?? 200, height: style.lineHeight)
    }
}

final class DeskFieldView: NSView, NSTextFieldDelegate {
    let field = NSTextField()
    var onType: (String) -> Void = { _ in }
    var ghost = ""
    var placeholder = ""
    var quiet = NSColor.placeholderTextColor
    var caret = NSColor.textColor

    init(font: NSFont) {
        super.init(frame: .zero)
        field.font = font
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.lineBreakMode = .byClipping
        field.usesSingleLineMode = true
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        addSubview(field)
        clipsToBounds = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override var isFlipped: Bool { true }

    private var editor: NSTextView? { field.currentEditor() as? NSTextView }

    func set(_ text: String) {
        guard editor?.hasMarkedText() != true, field.stringValue != text else { return }
        field.stringValue = text
        editor?.selectedRange = NSRange(location: text.utf16.count, length: 0)
    }

    override func layout() {
        super.layout()
        let height = field.intrinsicContentSize.height
        // The platform insets a field's text by 2 points at each side.
        field.frame = CGRect(
            x: -2, y: ((bounds.height - height) / 2).rounded(), width: bounds.width + 4,
            height: height)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        // After SwiftUI has placed it: a field without a size takes no keyboard.
        Task { [weak self] in self?.takeKeyboard() }
    }

    func takeKeyboard() {
        guard let window, editor == nil else { return }
        window.makeFirstResponder(field)
        editor?.insertionPointColor = caret
        editor?.selectedRange = NSRange(location: field.stringValue.utf16.count, length: 0)
    }

    /// Types a letter of a command's name past the input method, and any digit.
    /// What follows the first space may be a name in any script.
    func typeName(_ letter: String) -> Bool {
        guard let editor, !editor.hasMarkedText() else { return false }
        let before = (editor.string as NSString).substring(to: editor.selectedRange.location)
        guard !before.contains(" ") || "0"..."9" ~= letter else { return false }
        editor.insertText(letter, replacementRange: NSRange(location: NSNotFound, length: 0))
        return true
    }

    /// The placeholder or the ghost, on the field's own baseline.
    override func draw(_ dirty: NSRect) {
        let text = editor?.string ?? field.stringValue
        let quietly = text.isEmpty && ghost.isEmpty ? placeholder : ghost
        guard !quietly.isEmpty, editor?.hasMarkedText() != true, let font = field.font else {
            return
        }
        let taken = (text as NSString).size(withAttributes: [.font: font]).width
        guard taken < bounds.width else { return }
        let baseline = field.frame.minY + field.firstBaselineOffsetFromTop
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let line = NSAttributedString(
            string: quietly,
            attributes: [.font: font, .foregroundColor: quiet, .paragraphStyle: paragraph])
        let height = ceil(font.ascender - font.descender + font.leading)
        line.draw(
            with: CGRect(
                x: taken, y: baseline - font.ascender, width: bounds.width - taken, height: height),
            options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    func controlTextDidChange(_ notification: Notification) {
        needsDisplay = true
        guard editor?.hasMarkedText() != true else { return }
        onType(field.stringValue)
    }

    /// `<CR>`, `<Tab>` and `<Esc>` mean what the desk makes of them; the field
    /// itself would give the keyboard away or beep.
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector)
        -> Bool
    {
        [
            #selector(insertNewline), #selector(insertTab), #selector(insertBacktab),
            #selector(cancelOperation), #selector(moveUp), #selector(moveDown),
        ].contains(selector)
    }
}
