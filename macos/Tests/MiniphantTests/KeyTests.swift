import AppKit
import Carbon.HIToolbox
import MphantFFI
import Testing

@testable import Miniphant

/// Kinds of keyboards, as macOS numbers them.
private let ansi: UInt32 = 40
private let jis: UInt32 = 42

@MainActor
private func layout(_ name: String) throws -> KeyLayout {
    let wanted = [kTISPropertyInputSourceID as String: "com.apple.keylayout.\(name)"]
    let found = TISCreateInputSourceList(wanted as CFDictionary, true)?.takeRetainedValue()
    let sources = try #require(found as? [TISInputSource])
    return try #require(sources.first.flatMap(KeyLayout.init))
}

/// A key as Vim writes it, pressed on a layout.
private func press(
    _ code: Int, _ flags: NSEvent.ModifierFlags = [], on layout: KeyLayout, _ keyboard: UInt32
) -> String? {
    layout.key(UInt16(code), flags, on: keyboard).map(writtenKey)
}

/// The Latin layout beside a Japanese input method is ABC.
@MainActor
@Test(arguments: ["US", "ABC"])
func theKeysOfTheFlowComeFromAnAmericanKeyboard(name: String) throws {
    let us = try layout(name)
    #expect(press(kVK_ANSI_6, [.control, .shift], on: us, ansi) == "<C-^>")
    #expect(press(kVK_ANSI_6, .control, on: us, ansi) == "<C-6>")
    #expect(press(kVK_ANSI_Backslash, .control, on: us, ansi) == "<C-\\>")
    #expect(press(kVK_ANSI_LeftBracket, .control, on: us, ansi) == "<C-[>")
    #expect(press(kVK_ANSI_LeftBracket, .command, on: us, ansi) == "<D-[>")
    #expect(press(kVK_ANSI_RightBracket, .command, on: us, ansi) == "<D-]>")
    #expect(press(kVK_ANSI_LeftBracket, [.command, .shift], on: us, ansi) == "<D-{>")
    #expect(press(kVK_ANSI_Semicolon, .shift, on: us, ansi) == ":")
    // Another key than Tab.
    #expect(press(kVK_ANSI_I, .control, on: us, ansi) == "<C-i>")
    // What ⌥ types there is no reason to lose the chord.
    #expect(press(kVK_ANSI_P, .option, on: us, ansi) == "<M-p>")
    #expect(press(kVK_ANSI_N, [.command, .option], on: us, ansi) == "<D-M-n>")
}

@MainActor
@Test(arguments: ["US", "ABC"])
func theKeysOfTheFlowComeFromAJapaneseKeyboard(name: String) throws {
    let layout = try layout(name)
    // `^`, `¥`, `@` and `[` have keys of their own, in other places.
    #expect(press(kVK_ANSI_Equal, .control, on: layout, jis) == "<C-^>")
    #expect(press(kVK_JIS_Yen, .control, on: layout, jis) == "<C-\\>")
    #expect(press(kVK_ANSI_LeftBracket, .control, on: layout, jis) == "<C-@>")
    #expect(press(kVK_ANSI_RightBracket, .control, on: layout, jis) == "<C-[>")
    #expect(press(kVK_ANSI_RightBracket, .command, on: layout, jis) == "<D-[>")
    #expect(press(kVK_ANSI_Backslash, .command, on: layout, jis) == "<D-]>")
    #expect(press(kVK_ANSI_Quote, on: layout, jis) == ":")
    // What the key types is what it is, and with ⌥ it is the backslash.
    #expect(press(kVK_JIS_Yen, on: layout, jis) == "¥")
    #expect(press(kVK_JIS_Yen, .option, on: layout, jis) == "\\")
    #expect(press(kVK_JIS_Yen, .shift, on: layout, jis) == "|")
    // The keys for the input method are no space.
    #expect(press(kVK_JIS_Eisu, .control, on: layout, jis) == nil)
}

/// Where a sign can only be typed with ⌥ it is that sign, and no chord.
@MainActor
@Test func signsBehindOptionAreSigns() throws {
    let german = try layout("German")
    #expect(press(kVK_ANSI_5, .option, on: german, ansi) == "[")
    #expect(press(kVK_ANSI_5, [.option, .control], on: german, ansi) == "<C-[>")
    #expect(press(kVK_ANSI_7, [.option, .shift, .control], on: german, ansi) == "<C-\\>")
    #expect(press(kVK_ANSI_P, .option, on: german, ansi) == "<M-p>")
    // A dead key is its sign at once.
    #expect(press(kVK_ISO_Section, .control, on: german, ansi) == "<C-^>")
}

@MainActor
@Test func capsLockIsNoShiftOfAChord() throws {
    let us = try layout("US")
    #expect(press(kVK_ANSI_W, [.control, .capsLock], on: us, ansi) == "<C-w>")
    #expect(press(kVK_ANSI_W, .capsLock, on: us, ansi) == "W")
}

/// Ghostty has `cmd+[` for its splits without anybody having asked for it: back
/// and forward keep their keys. What the user wrote there counts.
@MainActor
@Test func ghosttysOwnKeysTakeNoneOfTheApps() {
    func binding(_ key: String, _ command: String) -> DeskBinding {
        DeskBinding(
            key: DeskKey(code: .char(key), ctrl: false, alt: false, shift: false, cmd: true),
            command: command)
    }
    func command(_ name: String, _ keys: [String]) -> DeskCommand {
        DeskCommand(name: name, title: "", keys: keys, shown: [], icon: nil)
    }
    let ghosttys = [binding("[", "window.previous"), binding("d", "window.vsplit")]
    let users = [binding("]", "window.next")]
    let commands = [
        command("jump.back", ["<C-o>", "<D-[>"]), command("jump.forward", ["<D-]>"]),
        command("window.vsplit", ["<D-d>"]),
    ]
    let wanted = SplitKeys.wanted(ghosttys + users, ghosttys: ghosttys, beside: commands)
    #expect(wanted == [ghosttys[1]] + users)
}
