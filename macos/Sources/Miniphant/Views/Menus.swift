import MphantFFI
import SwiftUI

/// The menu bar. Its items run the desk's commands by their names, so a menu
/// does what a key does; each shows the ⌘ key that runs it, the user's own
/// before the one it has here.
struct Menus: Commands {
    let model: AppModel

    var body: some Commands {
        let lang = model.language.resolved
        CommandGroup(replacing: .appSettings) {
            MenuButton(.settings, lang.t("Settings…", "設定…")) {
                model.settings = model.settings ?? model.lastSettingsPage
            }
            .keyboardShortcut(",")
            Item(model: model, name: "app.config")
        }
        CommandGroup(replacing: .newItem) {
            Item(model: model, name: "agent.new", key: "n")
            Item(model: model, name: "terminal.new", key: "n", [.command, .option])
            Item(model: model, name: "tab.new", key: "t")
            Divider()
            Item(model: model, name: "session.reopen", key: "t", [.command, .shift])
            Item(model: model, name: "session.resume")
            Divider()
            Item(model: model, name: "machine.add")
            Item(model: model, name: "device.add")
        }
        CommandGroup(replacing: .saveItem) {
            MenuButton(.x, lang.t("Close", "閉じる")) {
                if model.settings != nil {
                    model.settings = nil
                } else {
                    model.desk.run("window.close")
                }
            }
            .keyboardShortcut("w")
            Item(model: model, name: "tab.close", key: "w", [.command, .shift])
        }
        CommandGroup(after: .textEditing) {
            Item(model: model, name: "file.find", key: "p")
            Item(model: model, name: "file.grep", key: "f", [.command, .shift])
        }
        CommandGroup(before: .sidebar) {
            Item(model: model, name: "sidebar.toggle", key: "s", [.command, .control])
            Item(model: model, name: "sidebar.focus")
            Item(model: model, name: "sidebar.side")
            Divider()
            Item(model: model, name: "agent.chat", key: "e")
            Item(model: model, name: "agent.steps")
            Item(model: model, name: "agent.subagents")
            Item(model: model, name: "diff.show", key: "g", [.command, .shift])
            Item(model: model, name: "file.tree")
            Divider()
            MenuButton(.bellOff, lang.t("Clear Notifications", "通知を消去")) {
                model.dismissNotices()
            }
            .keyboardShortcut("k", modifiers: [.command, .shift])
            .disabled(model.notices.isEmpty)
            Divider()
        }
        CommandMenu(lang.t("Session", "セッション")) {
            Item(model: model, name: "session.find", key: "k")
            Item(model: model, name: "waiting.next", key: "j")
            Item(model: model, name: "agent.model")
            Item(model: model, name: "agent.take_back")
            Divider()
            Item(model: model, name: "session.previous", key: .upArrow, [.command, .option])
            Item(model: model, name: "session.next", key: .downArrow, [.command, .option])
            Item(model: model, name: "session.alternate")
            Divider()
            Item(model: model, name: "session.rename")
            Item(model: model, name: "session.pin")
            Item(model: model, name: "session.close")
            Divider()
            Item(model: model, name: "terminal.toggle")
            Item(model: model, name: "terminal.kill")
        }
        CommandMenu(lang.t("Split", "分割")) {
            ForEach(Self.splits, id: \.self) { group in
                ForEach(group, id: \.self) { Item(model: model, name: $0) }
                Divider()
            }
            Item(model: model, name: "tab.next", key: "]", [.command, .shift])
            Item(model: model, name: "tab.previous", key: "[", [.command, .shift])
        }
        CommandMenu(lang.t("Machine", "マシン")) {
            MachineItems(model: model)
        }
        CommandGroup(replacing: .help) {
            Item(model: model, name: "help.keys")
            Item(model: model, name: "help.commands", key: "p", [.command, .shift])
            Divider()
            Item(model: model, name: "app.welcome")
        }
    }

    private static let splits = [
        ["window.vsplit", "window.split", "window.close", "window.only"],
        ["window.left", "window.down", "window.up", "window.right", "window.last"],
        [
            "window.move_left", "window.move_down", "window.move_up", "window.move_right",
            "window.to_tab",
        ],
        [
            "window.equal", "window.zoom", "window.wider", "window.narrower", "window.taller",
            "window.shorter",
        ],
    ]
}

/// One command of the desk as a menu item. A view of its own, as menu items
/// only follow the model's changes from inside a view.
private struct Item: View {
    let model: AppModel
    let name: String
    let shortcut: KeyboardShortcut?

    init(
        model: AppModel, name: String, key: KeyEquivalent? = nil,
        _ modifiers: EventModifiers = .command
    ) {
        self.model = model
        self.name = name
        shortcut = key.map { KeyboardShortcut($0, modifiers: modifiers) }
    }

    var body: some View {
        if let command = model.desk.commands.first(where: { $0.name == name }) {
            MenuButton(icon: command.icon, command.title) {
                model.settings = nil
                model.desk.run(name)
            }
            .keyboardShortcut(command.keys.lazy.compactMap(MenuKey.shortcut).first ?? shortcut)
        }
    }
}

/// Reads the ⌘ keys the desk writes as Vim does: `<D-S-Left>`, `<D-{>`.
enum MenuKey {
    static func shortcut(_ keys: String) -> KeyboardShortcut? {
        guard keys.hasPrefix("<"), keys.hasSuffix(">"), keys.count > 2 else { return nil }
        var rest = keys.dropFirst().dropLast()
        var modifiers: EventModifiers = []
        let known: [(String, EventModifiers)] = [
            ("D-", .command), ("C-", .control), ("A-", .option), ("M-", .option), ("S-", .shift),
        ]
        while let (prefix, modifier) = known.first(where: { rest.hasPrefix($0.0) }),
            rest.count > prefix.count
        {
            modifiers.insert(modifier)
            rest = rest.dropFirst(prefix.count)
        }
        // Without ⌘ it is the terminal's as soon as it is not the desk's.
        guard modifiers.contains(.command) else { return nil }
        let named: [String: KeyEquivalent] = [
            "left": .leftArrow, "right": .rightArrow, "up": .upArrow, "down": .downArrow,
            "home": .home, "end": .end, "pageup": .pageUp, "pagedown": .pageDown, "cr": .return,
            "enter": .return, "esc": .escape, "tab": .tab, "space": .space, "bs": .delete,
            "del": .deleteForward,
        ]
        if let key = named[rest.lowercased()] {
            return KeyboardShortcut(key, modifiers: modifiers)
        }
        guard rest.count == 1, let character = rest.first else { return nil }
        // A menu says shift by itself.
        if character.isUppercase { modifiers.insert(.shift) }
        return KeyboardShortcut(
            KeyEquivalent(Character(character.lowercased())), modifiers: modifiers)
    }
}

/// Acts on the machine of the focused window's session, or the first one.
private struct MachineItems: View {
    let model: AppModel

    var body: some View {
        if let machine = model.desk.focusedMachine ?? model.machines.first {
            Section(machine.name) { MachineActions(model: model, machine: machine) }
        }
        Divider()
        Item(model: model, name: "machine.add")
        Item(model: model, name: "device.add")
        Item(model: model, name: "machine.doctor")
    }
}
