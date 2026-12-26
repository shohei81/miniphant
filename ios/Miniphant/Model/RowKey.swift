import Foundation

/// An entry of the row over a terminal's keyboard: a key a phone's keyboard
/// lacks, or a character that takes it several taps.
struct RowKey: Hashable, Identifiable, Sendable {
    enum Action: Hashable, Sendable {
        /// Held for the next key.
        case ctrl, alt
        case paste
        case key(String, ctrl: Bool = false, shift: Bool = false)
        case text(String)
    }

    struct Cap: Hashable, Sendable {
        /// What is on it; an icon where there is one.
        let label: String
        var symbol: Symbol?
        let action: Action
        /// What VoiceOver says where it could not read the label.
        var spoken: String?
    }

    /// What Settings keeps of it.
    let id: String
    /// What Settings calls it.
    let name: String
    /// Two for the arrows that belong together.
    let caps: [Cap]

    var holds: Bool { caps[0].action == .ctrl || caps[0].action == .alt }

    private init(_ id: String, _ name: String, _ caps: [Cap]) {
        self.id = id
        self.name = name
        self.caps = caps
    }

    private static func key(_ id: String, _ label: String, _ action: Action, spoken: String? = nil)
        -> RowKey
    {
        RowKey(id, label, [Cap(label: label, action: action, spoken: spoken)])
    }

    private static func text(_ character: String) -> RowKey {
        key(character, character, .text(character))
    }

    private static func ctrl(_ letter: String) -> RowKey {
        let capital = letter.uppercased()
        return key("ctrl_\(letter)", "^\(capital)", .key(letter, ctrl: true), spoken: "Control \(capital)")
    }

    /// The row until the user chooses another.
    static let usual: [RowKey] = [
        key("esc", "Esc", .key("esc"), spoken: "Escape"),
        key("tab", "Tab", .key("tab")),
        key("ctrl", "Ctrl", .ctrl, spoken: "Control"),
        key("alt", "Alt", .alt),
        text("/"),
        text("|"),
        RowKey(
            "up_down", String(localized: "Arrows up and down"),
            [
                Cap(
                    label: "↑", symbol: .arrowUp, action: .key("up"), spoken: String(localized: "Up")),
                Cap(
                    label: "↓", symbol: .arrowDown, action: .key("down"),
                    spoken: String(localized: "Down")),
            ]),
        RowKey(
            "paste", String(localized: "Paste"),
            [
                Cap(
                    label: "", symbol: .clipboardPaste, action: .paste,
                    spoken: String(localized: "Paste"))
            ]),
    ]

    /// Every key there is, those of the usual row first.
    static let all: [RowKey] =
        usual + [
            RowKey(
                "left_right", String(localized: "Arrows left and right"),
                [
                    Cap(
                        label: "←", symbol: .arrowLeft, action: .key("left"),
                        spoken: String(localized: "Left")),
                    Cap(
                        label: "→", symbol: .arrowRight, action: .key("right"),
                        spoken: String(localized: "Right")),
                ]),
            RowKey(
                "enter", String(localized: "Enter"),
                [
                    Cap(
                        label: "⏎", symbol: .cornerDownLeft, action: .key("enter"),
                        spoken: String(localized: "Enter"))
                ]),
            key("shift_tab", "⇧Tab", .key("tab", shift: true), spoken: "Shift Tab"),
        ]
        + ["-", "~", ":", "_", "*", "&", "$", "{", "}", "[", "]", "<", ">", "`", "\\", "#", "="].map(text)
        + ["c", "d", "r", "z"].map(ctrl)
        + [
            key("home", "Home", .key("home")),
            key("end", "End", .key("end")),
            key("page_up", "PgUp", .key("pageup"), spoken: "Page Up"),
            key("page_down", "PgDn", .key("pagedown"), spoken: "Page Down"),
        ]

    /// Those a dialog of an agent is answered with.
    static let dialog = named(["esc", "tab", "up_down", "left_right", "enter"])

    /// The keys with these ids, in their order; ids of keys there are no
    /// more are left out.
    static func named(_ ids: [String]) -> [RowKey] {
        ids.compactMap { id in all.first { $0.id == id } }
    }
}
