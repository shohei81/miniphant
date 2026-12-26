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
    private var layout: Data?

    private init() {
        DistributedNotificationCenter.default().addObserver(
            forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
            object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.layout = nil }
        }
    }

    /// The key press as the desk takes it; `nil` for a key that is nothing
    /// to it, such as the ones that switch the input method.
    func key(_ event: NSEvent) -> DeskKey? {
        let flags = event.modifierFlags
        let named = Self.named[Int(event.keyCode)]
        guard
            let code = named
                ?? text(
                    event.keyCode, shift: flags.contains(.shift), caps: flags.contains(.capsLock)
                )
                .map({ DeskCode.char($0) })
        else { return nil }
        // A character has the shift in it already.
        let shift = named != nil && flags.contains(.shift)
        return DeskKey(
            code: code, ctrl: flags.contains(.control), alt: flags.contains(.option), shift: shift,
            cmd: flags.contains(.command))
    }

    /// What the key of this event types without its modifiers.
    func text(of event: NSEvent?) -> String? {
        guard let event, event.type == .keyDown else { return nil }
        return text(event.keyCode, shift: event.modifierFlags.contains(.shift))
    }

    /// What the key at `code` types on the Latin layout; `nil` for one that
    /// types nothing there.
    func text(_ code: UInt16, shift: Bool, caps: Bool = false) -> String? {
        guard !Self.switching.contains(Int(code)),
            let layout = layout ?? Self.currentLayout()
        else { return nil }
        self.layout = layout
        var modifiers = 0
        if shift { modifiers |= shiftKey }
        if caps { modifiers |= alphaLock }
        return layout.withUnsafeBytes { bytes -> String? in
            guard let table = bytes.baseAddress?.assumingMemoryBound(to: UCKeyboardLayout.self)
            else { return nil }
            var dead: UInt32 = 0
            var length = 0
            var characters = [UniChar](repeating: 0, count: 4)
            let status = UCKeyTranslate(
                table, code, UInt16(kUCKeyActionDown), UInt32(modifiers >> 8 & 0xff),
                UInt32(LMGetKbdType()), OptionBits(kUCKeyTranslateNoDeadKeysMask), &dead,
                characters.count, &length, &characters)
            guard status == noErr, length > 0 else { return nil }
            let text = String(utf16CodeUnits: characters, count: length)
            guard text.count == 1, let scalar = text.unicodeScalars.first,
                scalar.value >= 0x20, scalar.value != 0x7f
            else { return nil }
            return text
        }
    }

    /// The character the key that types `character` types with shift.
    func shifted(_ character: String) -> String? {
        for code in UInt16(0)..<128 where Self.named[Int(code)] == nil {
            if text(code, shift: false) == character { return text(code, shift: true) }
        }
        return nil
    }

    private static func currentLayout() -> Data? {
        guard
            let source = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue(),
            let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData)
        else { return nil }
        return Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue() as Data
    }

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
