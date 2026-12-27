import Testing
import UIKit

@testable import Miniphant

@MainActor
struct TerminalInputTests {
    private final class Heard: TerminalTyping {
        var all: [String] = []
        func type(_ text: String) { all.append(text) }
        func press(_ key: String, ctrl: Bool, alt: Bool, shift: Bool) {
            all.append("\(ctrl ? "ctrl+" : "")\(alt ? "alt+" : "")\(shift ? "shift+" : "")\(key)")
        }
        func paste(_ text: String) {}
        func typingChanged() {}
    }

    private let input = TerminalInput()
    private let heard = Heard()

    init() { input.typing = heard }

    /// UIKit drops a key whose command its view says it cannot perform.
    @Test func theKeysOfAnAttachedKeyboardArrive() throws {
        for (key, flags, said) in [
            (UIKeyCommand.inputEscape, [], "esc"), (UIKeyCommand.inputUpArrow, [], "up"),
            ("\t", .shift, "shift+tab"), ("c", .control, "ctrl+c"),
        ] as [(String, UIKeyModifierFlags, String)] {
            let command = try #require(
                input.keyCommands?.first { $0.input == key && $0.modifierFlags == flags })
            let action = try #require(command.action)
            #expect(input.canPerformAction(action, withSender: command), "\(said)")
            input.perform(action, with: command)
            #expect(heard.all.last == said)
        }
    }

    @Test func aLinesEndIsTheEnterKey() {
        input.text = "echo hello\n"
        input.textViewDidChange(input)
        #expect(heard.all == ["echo hello", "enter"])
        #expect(input.text.isEmpty)
    }
}
