import UIKit

/// What a terminal hears from the keyboard.
@MainActor
protocol TerminalTyping: AnyObject {
    func type(_ text: String)
    func press(_ key: String, ctrl: Bool, alt: Bool, shift: Bool)
    func paste(_ text: String)
    /// The keyboard came or went.
    func typingChanged()
}

/// The keyboard of a terminal, on screen or attached.
///
/// A text view, because that is what gets input methods right: what they
/// compose stands in it, at the terminal's cursor, and goes to the program
/// once it is settled. Between keystrokes it is empty.
final class TerminalInput: UITextView, UITextViewDelegate {
    weak var typing: (any TerminalTyping)?

    /// Whether letters are commands now, as in Vim's Normal mode: then the
    /// keyboard is one of Latin letters whichever was chosen.
    var takesCommands = false {
        didSet {
            guard takesCommands != oldValue else { return }
            keyboardType = takesCommands ? .asciiCapable : .default
            reloadInputViews()
        }
    }

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        backgroundColor = .clear
        isScrollEnabled = false
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        textContainer.widthTracksTextView = false
        textContainer.maximumNumberOfLines = 1
        autocorrectionType = .no
        autocapitalizationType = .none
        spellCheckingType = .no
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        // The program draws the cursor.
        tintColor = .clear
        accessibilityElementsHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// Touches belong to the terminal behind it.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { false }

    override func becomeFirstResponder() -> Bool {
        guard !AppLock.covers else { return false }
        let became = super.becomeFirstResponder()
        typing?.typingChanged()
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        typing?.typingChanged()
        return resigned
    }

    // MARK: - Text

    func textViewDidChange(_ textView: UITextView) {
        // What is composed is no text yet; it hides what it stands on.
        let composing = markedTextRange != nil
        backgroundColor = composing ? superview?.backgroundColor : .clear
        guard !composing, !text.isEmpty else { return }
        let typed = text!
        text = ""
        // A line's end is the Enter key, not a character.
        for (index, line) in typed.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if index > 0 { typing?.press("enter", ctrl: false, alt: false, shift: false) }
            if !line.isEmpty { typing?.type(String(line)) }
        }
    }

    override func deleteBackward() {
        if text.isEmpty {
            typing?.press("backspace", ctrl: false, alt: false, shift: false)
        } else {
            super.deleteBackward()
        }
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        // Key commands are asked for here, too.
        action == #selector(pressed(_:))
            || action == #selector(UIResponderStandardEditActions.paste(_:))
                && UIPasteboard.general.hasStrings
    }

    override func paste(_ sender: Any?) {
        guard let text = UIPasteboard.general.string else { return }
        typing?.paste(text)
    }

    // MARK: - Keys

    /// The keys that are no text. As key commands rather than presses, so
    /// that they repeat while held.
    override var keyCommands: [UIKeyCommand]? {
        // An input method needs its arrows, Enter and Esc for itself.
        markedTextRange == nil ? Self.commands : nil
    }

    private static let named: [(input: String, key: String)] =
        [
            (UIKeyCommand.inputEscape, "esc"), (UIKeyCommand.inputUpArrow, "up"),
            (UIKeyCommand.inputDownArrow, "down"), (UIKeyCommand.inputLeftArrow, "left"),
            (UIKeyCommand.inputRightArrow, "right"), (UIKeyCommand.inputHome, "home"),
            (UIKeyCommand.inputEnd, "end"), (UIKeyCommand.inputPageUp, "pageup"),
            (UIKeyCommand.inputPageDown, "pagedown"), (UIKeyCommand.inputDelete, "delete"),
            (UIKeyCommand.f1, "f1"), (UIKeyCommand.f2, "f2"), (UIKeyCommand.f3, "f3"),
            (UIKeyCommand.f4, "f4"), (UIKeyCommand.f5, "f5"), (UIKeyCommand.f6, "f6"),
            (UIKeyCommand.f7, "f7"), (UIKeyCommand.f8, "f8"), (UIKeyCommand.f9, "f9"),
            (UIKeyCommand.f10, "f10"), (UIKeyCommand.f11, "f11"), (UIKeyCommand.f12, "f12"),
            ("\t", "tab"), ("\r", "enter"), ("\u{8}", "backspace"), (" ", "space"),
        ]

    /// Keys that are text, or handled as it, when no modifier is held.
    private static let textual: Set<String> = ["enter", "backspace", "space"]

    private static let commands: [UIKeyCommand] = {
        let modifiers: [UIKeyModifierFlags] = [
            [], .shift, .control, .alternate, [.control, .shift], [.alternate, .shift],
            [.control, .alternate],
        ]
        var commands: [UIKeyCommand] = []
        for (input, key) in named {
            for flags in modifiers {
                if textual.contains(key), flags.isEmpty { continue }
                if key == "space", flags == .shift { continue }
                commands.append(command(input, flags))
            }
        }
        // With Shift a character is another one already; only Ctrl and Alt
        // make a key of it.
        for character in "abcdefghijklmnopqrstuvwxyz0123456789[]\\;',./-=`" {
            for flags in [UIKeyModifierFlags.control, .alternate, [.control, .alternate]] {
                commands.append(command(String(character), flags))
            }
        }
        return commands
    }()

    private static func command(_ input: String, _ flags: UIKeyModifierFlags) -> UIKeyCommand {
        let command = UIKeyCommand(
            input: input, modifierFlags: flags, action: #selector(TerminalInput.pressed(_:)))
        // Before the text view moves its own cursor or the focus moves on.
        command.wantsPriorityOverSystemBehavior = true
        return command
    }

    @objc private func pressed(_ command: UIKeyCommand) {
        guard let input = command.input else { return }
        typing?.press(
            Self.named.first { $0.input == input }?.key ?? input,
            ctrl: command.modifierFlags.contains(.control),
            alt: command.modifierFlags.contains(.alternate),
            shift: command.modifierFlags.contains(.shift))
    }
}
