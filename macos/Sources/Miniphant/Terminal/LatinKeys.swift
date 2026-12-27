import AppKit
import Carbon.HIToolbox
import MphantFFI

/// The keyboard as a Latin layout reads it, whatever input method is on:
/// the app's keys, and an agent's Vim commands, are letters while the user
/// writes Japanese too.
@MainActor
final class LatinKeys {
    static let shared = LatinKeys()

    /// The Latin layout the user last typed with, until the input source
    /// changes.
    private var known: KeyLayout?
    private var layout: KeyLayout? {
        if known == nil { known = KeyLayout.current() }
        return known
    }

    /// What the user types now are no Latin letters: kana, or those of another
    /// script.
    private var isForeign: Bool?
    var typesOtherLetters: Bool {
        if isForeign == nil { isForeign = !KeyLayout.typesLatin() }
        return isForeign ?? false
    }

    private init() {
        DistributedNotificationCenter.default().addObserver(
            forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
            object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.known = nil
                self?.isForeign = nil
            }
        }
    }

    /// The key press as the desk takes it; `nil` for a key that is nothing
    /// to it, such as the ones that switch the input method.
    func key(_ event: NSEvent) -> DeskKey? {
        KeyLayout.named(event.keyCode, event.modifierFlags)
            ?? layout?.key(event.keyCode, event.modifierFlags, on: Self.keyboard(of: event))
    }

    /// What the key at `code` types on the Latin layout; `nil` for one that
    /// types nothing there.
    func text(_ code: UInt16, shift: Bool, caps: Bool = false) -> String? {
        layout?.text(code, shift: shift, caps: caps)
    }

    /// The character libghostty makes a control character of.
    func unshifted(_ event: NSEvent) -> String? {
        let text = layout?.text(event.keyCode, shift: false, on: Self.keyboard(of: event))
        return event.modifierFlags.contains(.control) ? text.map(KeyLayout.chord) : text
    }

    /// The character the key that types `character` types with shift.
    func shifted(_ character: String) -> String? { layout?.shifted(character) }

    /// The character without shift of the key that types this one with it.
    func plain(of shifted: String) -> String? { layout?.plain(of: shifted) }

    /// What ⌥ makes of a key in a text field, where the user's terminals have
    /// it type at all.
    func typedWithOption(_ event: NSEvent) -> String? {
        let flags = event.modifierFlags
        guard let layout, flags.contains(.option), flags.isDisjoint(with: [.control, .command]),
            !(GhosttyRuntime.shared?.optionIsAlt(flags) ?? layout.optionIsAlt)
        else { return nil }
        return layout.text(
            event.keyCode, shift: flags.contains(.shift), caps: flags.contains(.capsLock),
            option: true, on: Self.keyboard(of: event))
    }

    /// The kind of keyboard it was pressed on: a Japanese one beside an American
    /// one has other characters under the same codes.
    private static func keyboard(of event: NSEvent) -> UInt32 {
        let told = event.cgEvent?.getIntegerValueField(.keyboardEventKeyboardType) ?? 0
        return told > 0 ? UInt32(truncatingIfNeeded: told) : UInt32(LMGetKbdType())
    }
}

/// A Latin keyboard layout of macOS.
struct KeyLayout {
    /// e.g. `com.apple.keylayout.US`.
    private let id: String
    private let data: Data

    init?(_ source: TISInputSource) {
        guard let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData),
            let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID)
        else { return nil }
        data = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue() as Data
        self.id = Unmanaged<CFString>.fromOpaque(id).takeUnretainedValue() as String
    }

    static func current() -> KeyLayout? {
        TISCopyCurrentASCIICapableKeyboardLayoutInputSource().flatMap {
            Self($0.takeRetainedValue())
        }
    }

    /// Whether the input source that is on types them, as each mode of an input
    /// method is one.
    static func typesLatin() -> Bool {
        guard let source = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
            let told = TISGetInputSourceProperty(source, kTISPropertyInputSourceIsASCIICapable)
        else { return true }
        return CFBooleanGetValue(Unmanaged<CFBoolean>.fromOpaque(told).takeUnretainedValue())
    }

    /// Where terminals take ⌥ for Alt unless told otherwise, as Ghostty does: on
    /// these it types nothing people look for.
    var optionIsAlt: Bool {
        ["com.apple.keylayout.US", "com.apple.keylayout.USInternational"].contains(id)
    }

    /// The key press as the desk takes it, of a key that is a character.
    func key(
        _ code: UInt16, _ flags: NSEvent.ModifierFlags, on keyboard: UInt32
    ) -> DeskKey? {
        let (ctrl, cmd) = (flags.contains(.control), flags.contains(.command))
        let shift = flags.contains(.shift)
        guard
            var text = text(
                code, shift: shift, caps: flags.contains(.capsLock) && !ctrl && !cmd, on: keyboard)
        else { return nil }
        var alt = flags.contains(.option)
        if alt, !cmd, let typed = onlyWithOption(code, shift: shift, on: keyboard) {
            text = typed
            alt = false
        }
        if ctrl || alt || cmd { text = Self.chord(text) }
        // A character has the shift in it already.
        return DeskKey(code: .char(text), ctrl: ctrl, alt: alt, shift: false, cmd: cmd)
    }

    /// The key of a Japanese keyboard that says `¥` is the backslash of all
    /// others.
    static func chord(_ text: String) -> String { text == "¥" ? "\\" : text }

    /// The sign ⌥ makes of a key when no key types it without: `[` and `\` on a
    /// German keyboard, `\` on a Japanese one. It is that sign then, not a chord.
    private func onlyWithOption(_ code: UInt16, shift: Bool, on keyboard: UInt32) -> String? {
        guard let typed = text(code, shift: shift, option: true, on: keyboard),
            typed.utf8.count == 1,
            !Self.characters.contains(where: { code in
                [false, true].contains { text(code, shift: $0, on: keyboard) == typed }
            })
        else { return nil }
        return typed
    }

    func text(
        _ code: UInt16, shift: Bool, caps: Bool = false, option: Bool = false,
        on keyboard: UInt32 = UInt32(LMGetKbdType())
    ) -> String? {
        guard !Self.switching.contains(Int(code)) else { return nil }
        var modifiers = 0
        if shift { modifiers |= shiftKey }
        if caps { modifiers |= alphaLock }
        if option { modifiers |= optionKey }
        return data.withUnsafeBytes { bytes -> String? in
            guard let table = bytes.baseAddress?.assumingMemoryBound(to: UCKeyboardLayout.self)
            else { return nil }
            var dead: UInt32 = 0
            var length = 0
            var characters = [UniChar](repeating: 0, count: 4)
            let status = UCKeyTranslate(
                table, code, UInt16(kUCKeyActionDown), UInt32(modifiers >> 8 & 0xff), keyboard,
                OptionBits(kUCKeyTranslateNoDeadKeysMask), &dead, characters.count, &length,
                &characters)
            guard status == noErr, length > 0 else { return nil }
            let text = String(utf16CodeUnits: characters, count: length)
            guard text.count == 1, let scalar = text.unicodeScalars.first,
                scalar.value >= 0x20, scalar.value != 0x7f
            else { return nil }
            return text
        }
    }

    func shifted(_ character: String) -> String? {
        let code = Self.characters.first { text($0, shift: false) == character }
        return code.flatMap { text($0, shift: true) }
    }

    func plain(of shifted: String) -> String? {
        let code = Self.characters.first { text($0, shift: true) == shifted }
        return code.flatMap { text($0, shift: false) }
    }

    /// The key press of a key that is no character.
    static func named(_ code: UInt16, _ flags: NSEvent.ModifierFlags) -> DeskKey? {
        named[Int(code)].map {
            DeskKey(
                code: $0, ctrl: flags.contains(.control), alt: flags.contains(.option),
                shift: flags.contains(.shift), cmd: flags.contains(.command))
        }
    }

    private static let characters = (UInt16(0)..<128).filter { named[Int($0)] == nil }

    /// The keys beside the space bar of a Japanese keyboard, which switch the
    /// input method. The Latin layout has a space there.
    private static let switching: Set = [kVK_JIS_Eisu, kVK_JIS_Kana]

    /// The keys that are no characters, by their virtual key codes.
    private static let named: [Int: DeskCode] = {
        var keys: [Int: DeskCode] = [
            kVK_Return: .enter, kVK_ANSI_KeypadEnter: .enter, kVK_Escape: .esc, kVK_Tab: .tab,
            kVK_Delete: .backspace, kVK_ForwardDelete: .delete,
            kVK_UpArrow: .up, kVK_DownArrow: .down, kVK_LeftArrow: .left, kVK_RightArrow: .right,
            kVK_Home: .home, kVK_End: .end, kVK_PageUp: .pageUp, kVK_PageDown: .pageDown,
        ]
        let functions = [
            kVK_F1, kVK_F2, kVK_F3, kVK_F4, kVK_F5, kVK_F6, kVK_F7, kVK_F8, kVK_F9, kVK_F10,
            kVK_F11, kVK_F12, kVK_F13, kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19,
            kVK_F20,
        ]
        for (index, code) in functions.enumerated() {
            keys[code] = .f(UInt8(index + 1))
        }
        return keys
    }()
}
