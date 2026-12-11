import AppKit
import Carbon.HIToolbox
import GhosttyKit
import SwiftUI

/// A key of the user's terminal configuration that acts on panes: their
/// `new_split`, `goto_split`, `resize_split`, `equalize_splits` and
/// `close_surface` keybinds, which the app honours in every pane, the ones
/// without a terminal too.
struct PaneKey {
    let command: PaneCommand
    private let key: Key
    private let modifiers: NSEvent.ModifierFlags

    private enum Key: Equatable {
        /// What the key types without modifiers, lowercased.
        case character(String)
        /// A key that types nothing, by its virtual key code.
        case special(UInt16, KeyEquivalent?)
    }

    /// The keys of the configuration the terminals run with; empty when the
    /// terminal engine could not start.
    @MainActor static var all: [PaneKey] { GhosttyRuntime.shared?.paneKeys ?? [] }

    /// The command a key press asks for, if any.
    @MainActor static func command(for event: NSEvent) -> PaneKey? {
        all.first { $0.matches(event) }
    }

    /// The resize the configuration binds for a direction, by its amount;
    /// Ghostty's default amount where nothing is bound.
    @MainActor static func resize(_ direction: PaneDirection) -> PaneCommand {
        for key in all {
            if case .resize(direction, _) = key.command { return key.command }
        }
        return .resize(direction, points: 10)
    }

    /// The menu shortcut of a command, if a key that is not also used to
    /// move through text is bound to it. Those are left out of the menu, so
    /// that a text field keeps them.
    @MainActor static func shortcut(for command: PaneCommand) -> KeyboardShortcut? {
        guard let key = all.first(where: { $0.command == command }), !key.movesThroughText
        else { return nil }
        let equivalent: KeyEquivalent? =
            switch key.key {
            case .character(let text): text.first.map { KeyEquivalent($0) }
            case .special(_, let equivalent): equivalent
            }
        return equivalent.map {
            KeyboardShortcut($0, modifiers: SwiftUI.EventModifiers(key.modifiers))
        }
    }

    func matches(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown,
            event.modifierFlags.intersection(Self.relevant) == modifiers
        else { return false }
        switch key {
        case .character(let text):
            // What the key types unshifted, as libghostty matches; what it
            // types with shift where the layout has no such key.
            let unshifted = event.characters(byApplyingModifiers: []) ?? ""
            return (unshifted.isEmpty ? event.charactersIgnoringModifiers ?? "" : unshifted)
                .lowercased() == text
        case .special(let code, _):
            return event.keyCode == code
        }
    }

    /// Arrows and the keys beside them, which also move a text field's caret.
    var movesThroughText: Bool {
        guard case .special(let code, _) = key else { return false }
        return Self.textMovement.contains(code)
    }

    private static let relevant: NSEvent.ModifierFlags = [.command, .shift, .option, .control]

    private static let textMovement: Set<UInt16> = [
        UInt16(kVK_LeftArrow), UInt16(kVK_RightArrow), UInt16(kVK_UpArrow),
        UInt16(kVK_DownArrow), UInt16(kVK_Home), UInt16(kVK_End), UInt16(kVK_PageUp),
        UInt16(kVK_PageDown),
    ]

    /// A named key a binding can use, as AppKit knows it.
    private static func special(_ key: ghostty_input_key_e) -> (Int, KeyEquivalent?)? {
        switch key {
        case GHOSTTY_KEY_ARROW_LEFT: (kVK_LeftArrow, .leftArrow)
        case GHOSTTY_KEY_ARROW_RIGHT: (kVK_RightArrow, .rightArrow)
        case GHOSTTY_KEY_ARROW_UP: (kVK_UpArrow, .upArrow)
        case GHOSTTY_KEY_ARROW_DOWN: (kVK_DownArrow, .downArrow)
        case GHOSTTY_KEY_HOME: (kVK_Home, .home)
        case GHOSTTY_KEY_END: (kVK_End, .end)
        case GHOSTTY_KEY_PAGE_UP: (kVK_PageUp, .pageUp)
        case GHOSTTY_KEY_PAGE_DOWN: (kVK_PageDown, .pageDown)
        case GHOSTTY_KEY_ENTER: (kVK_Return, .return)
        case GHOSTTY_KEY_TAB: (kVK_Tab, .tab)
        case GHOSTTY_KEY_SPACE: (kVK_Space, .space)
        case GHOSTTY_KEY_ESCAPE: (kVK_Escape, .escape)
        case GHOSTTY_KEY_BACKSPACE: (kVK_Delete, .delete)
        case GHOSTTY_KEY_DELETE: (kVK_ForwardDelete, .deleteForward)
        default: nil
        }
    }

    /// The pane keys a configuration binds. A `resize_split` binding names
    /// its amount, and libghostty only finds a binding by its whole action,
    /// so every amount up to `largestResize` points is looked for.
    static func keys(in config: ghostty_config_t) -> [PaneKey] {
        var actions: [(String, PaneCommand)] = [
            ("goto_split:previous", .focus(.previous)),
            ("goto_split:next", .focus(.next)),
            ("equalize_splits", .equalize),
            ("close_surface", .close),
        ]
        for direction in PaneDirection.allCases {
            let name = direction.ghosttyName
            actions.append(("new_split:\(name)", .split(direction)))
            actions.append(("goto_split:\(name)", .focus(.toward(direction))))
            for points in 1...largestResize {
                actions.append(
                    ("resize_split:\(name),\(points)", .resize(direction, points: points)))
            }
        }
        return actions.compactMap { action, command in
            let trigger = action.withCString {
                ghostty_config_trigger(config, $0, UInt(strlen($0)))
            }
            return PaneKey(trigger, command: command)
        }
    }

    private static let largestResize = 400

    private init?(_ trigger: ghostty_input_trigger_s, command: PaneCommand) {
        switch trigger.tag {
        case GHOSTTY_TRIGGER_UNICODE:
            guard trigger.key.unicode != 0, let scalar = UnicodeScalar(trigger.key.unicode)
            else { return nil }
            key = .character(String(Character(scalar)).lowercased())
        case GHOSTTY_TRIGGER_PHYSICAL:
            guard let (code, equivalent) = Self.special(trigger.key.physical) else { return nil }
            key = .special(UInt16(code), equivalent)
        default:
            return nil
        }
        var modifiers: NSEvent.ModifierFlags = []
        let mods = trigger.mods.rawValue
        if mods & GHOSTTY_MODS_SHIFT.rawValue != 0 { modifiers.insert(.shift) }
        if mods & GHOSTTY_MODS_CTRL.rawValue != 0 { modifiers.insert(.control) }
        if mods & GHOSTTY_MODS_ALT.rawValue != 0 { modifiers.insert(.option) }
        if mods & GHOSTTY_MODS_SUPER.rawValue != 0 { modifiers.insert(.command) }
        self.modifiers = modifiers
        self.command = command
    }
}

extension PaneDirection {
    /// The direction's name in libghostty's actions.
    fileprivate var ghosttyName: String {
        switch self {
        case .left: "left"
        case .right: "right"
        case .up: "up"
        case .down: "down"
        }
    }
}

extension PaneCommand {
    /// The pane command of an action libghostty asks the host to perform,
    /// from a keybind the app did not take before the terminal saw it.
    init?(_ action: ghostty_action_s) {
        switch action.tag {
        case GHOSTTY_ACTION_NEW_SPLIT:
            switch action.action.new_split {
            case GHOSTTY_SPLIT_DIRECTION_LEFT: self = .split(.left)
            case GHOSTTY_SPLIT_DIRECTION_UP: self = .split(.up)
            case GHOSTTY_SPLIT_DIRECTION_DOWN: self = .split(.down)
            default: self = .split(.right)
            }
        case GHOSTTY_ACTION_GOTO_SPLIT:
            switch action.action.goto_split {
            case GHOSTTY_GOTO_SPLIT_PREVIOUS: self = .focus(.previous)
            case GHOSTTY_GOTO_SPLIT_NEXT: self = .focus(.next)
            case GHOSTTY_GOTO_SPLIT_LEFT: self = .focus(.toward(.left))
            case GHOSTTY_GOTO_SPLIT_RIGHT: self = .focus(.toward(.right))
            case GHOSTTY_GOTO_SPLIT_UP: self = .focus(.toward(.up))
            case GHOSTTY_GOTO_SPLIT_DOWN: self = .focus(.toward(.down))
            default: return nil
            }
        case GHOSTTY_ACTION_RESIZE_SPLIT:
            let resize = action.action.resize_split
            let direction: PaneDirection =
                switch resize.direction {
                case GHOSTTY_RESIZE_SPLIT_LEFT: .left
                case GHOSTTY_RESIZE_SPLIT_RIGHT: .right
                case GHOSTTY_RESIZE_SPLIT_UP: .up
                default: .down
                }
            self = .resize(direction, points: Int(resize.amount))
        case GHOSTTY_ACTION_EQUALIZE_SPLITS:
            self = .equalize
        default:
            return nil
        }
    }
}

extension SwiftUI.EventModifiers {
    fileprivate init(_ flags: NSEvent.ModifierFlags) {
        self = []
        if flags.contains(.command) { insert(.command) }
        if flags.contains(.shift) { insert(.shift) }
        if flags.contains(.option) { insert(.option) }
        if flags.contains(.control) { insert(.control) }
    }
}
