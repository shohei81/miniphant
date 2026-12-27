import GhosttyKit
import MphantFFI

/// The keys of the user's Ghostty configuration that act on splits, which
/// work everywhere here too. A program that runs in the terminal never sees
/// them, as in Ghostty.
@MainActor
enum SplitKeys {
    /// What the configuration binds now, each key with the command of the
    /// app that does what Ghostty would.
    static func all(in config: ghostty_config_t) -> [DeskBinding] {
        actions.compactMap { action, command in
            let trigger = action.withCString {
                ghostty_config_trigger(config, $0, UInt(strlen($0)))
            }
            return key(trigger).map { DeskBinding(key: $0, command: command) }
        }
    }

    /// What the user bound counts before the keys of the app; what Ghostty binds
    /// by itself after them: its `cmd+[` goes to another split, the app's back.
    static func wanted(
        _ bound: [DeskBinding], ghosttys: [DeskBinding], beside commands: [DeskCommand]
    ) -> [DeskBinding] {
        bound.filter { binding in
            guard ghosttys.contains(binding) else { return true }
            let key = writtenKey(key: binding.key)
            return !commands.contains { $0.name != binding.command && $0.keys.contains(key) }
        }
    }

    /// A `resize_split` binding names its amount, and libghostty finds a
    /// binding only by its whole action, so every amount up to this many
    /// points is looked for.
    private static let largestResize = 400

    private static let actions: [(String, String)] = {
        var actions = [
            ("new_split:right", "window.vsplit"), ("new_split:left", "window.vsplit"),
            ("new_split:down", "window.split"), ("new_split:up", "window.split"),
            ("new_split:auto", "window.vsplit"),
            ("goto_split:left", "window.left"), ("goto_split:right", "window.right"),
            ("goto_split:up", "window.up"), ("goto_split:down", "window.down"),
            ("goto_split:next", "window.next"), ("goto_split:previous", "window.previous"),
            ("toggle_split_zoom", "window.zoom"), ("equalize_splits", "window.equal"),
            ("close_surface", "window.close"),
        ]
        for (direction, command) in [
            ("left", "window.narrower"), ("right", "window.wider"), ("up", "window.shorter"),
            ("down", "window.taller"),
        ] {
            actions += (1...largestResize).map { ("resize_split:\(direction),\($0)", command) }
        }
        return actions
    }()

    private static func key(_ trigger: ghostty_input_trigger_s) -> DeskKey? {
        let mods = trigger.mods.rawValue
        let has = { (mod: ghostty_input_mods_e) in mods & mod.rawValue != 0 }
        let shift = has(GHOSTTY_MODS_SHIFT)
        let code: DeskCode
        var named = false
        switch trigger.tag {
        case GHOSTTY_TRIGGER_UNICODE:
            guard trigger.key.unicode != 0, let scalar = UnicodeScalar(trigger.key.unicode)
            else { return nil }
            let text = String(Character(scalar)).lowercased()
            // Ghostty names the key; the desk the character it types.
            guard let typed = shift ? LatinKeys.shared.shifted(text) : text else { return nil }
            code = .char(typed)
        case GHOSTTY_TRIGGER_PHYSICAL:
            guard let known = physical(trigger.key.physical) else { return nil }
            code = known
            named = true
        default:
            return nil
        }
        return DeskKey(
            code: code, ctrl: has(GHOSTTY_MODS_CTRL), alt: has(GHOSTTY_MODS_ALT),
            shift: named && shift, cmd: has(GHOSTTY_MODS_SUPER))
    }

    private static func physical(_ key: ghostty_input_key_e) -> DeskCode? {
        switch key {
        case GHOSTTY_KEY_ARROW_LEFT: .left
        case GHOSTTY_KEY_ARROW_RIGHT: .right
        case GHOSTTY_KEY_ARROW_UP: .up
        case GHOSTTY_KEY_ARROW_DOWN: .down
        case GHOSTTY_KEY_HOME: .home
        case GHOSTTY_KEY_END: .end
        case GHOSTTY_KEY_PAGE_UP: .pageUp
        case GHOSTTY_KEY_PAGE_DOWN: .pageDown
        case GHOSTTY_KEY_ENTER: .enter
        case GHOSTTY_KEY_TAB: .tab
        case GHOSTTY_KEY_SPACE: .char(" ")
        case GHOSTTY_KEY_ESCAPE: .esc
        case GHOSTTY_KEY_BACKSPACE: .backspace
        case GHOSTTY_KEY_DELETE: .delete
        default: nil
        }
    }
}
