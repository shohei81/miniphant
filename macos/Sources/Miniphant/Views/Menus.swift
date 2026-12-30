import MphantFFI
import SwiftUI

/// The menu bar. Its items run the desk's commands by their names, so a menu
/// does what a key does; each shows the key that runs it now, a ⌘ key where it
/// has one.
struct Menus: Commands {
    let model: AppModel

    var body: some Commands {
        let lang = model.language.resolved
        CommandGroup(replacing: .appSettings) {
            MenuButton(.settings, lang.t("Settings…", "設定…")) {
                model.settings = model.settings ?? model.lastSettingsPage
            }
            .keyboardShortcut(shortcut(of: "app.settings"))
            Item(model: model, name: "app.config")
        }
        CommandGroup(replacing: .newItem) {
            Item(model: model, name: "agent.new")
            Item(model: model, name: "terminal.new")
            Item(model: model, name: "tab.new")
            Divider()
            Item(model: model, name: "session.reopen")
            Item(model: model, name: "session.resume")
            Divider()
            Item(model: model, name: "machine.add")
            Item(model: model, name: "device.add")
        }
        CommandGroup(replacing: .saveItem) {
            // Closing leaves the session as it is; what ends one is in its menu.
            MenuButton(
                .x, model.settings == nil ? title(of: "window.close") : lang.t("Close", "閉じる")
            ) {
                if model.settings != nil {
                    model.settings = nil
                } else {
                    model.desk.run("window.close")
                }
            }
            .keyboardShortcut(shortcut(of: "window.close"))
            Item(model: model, name: "tab.close")
        }
        CommandGroup(after: .textEditing) {
            Item(model: model, name: "read.search")
            Item(model: model, name: "file.find")
            Item(model: model, name: "file.grep")
        }
        CommandGroup(before: .sidebar) {
            Items(model: model, groups: Self.views)
            MenuButton(.bellOff, lang.t("Clear Notifications", "通知を消去")) {
                model.dismissNotices()
            }
            .keyboardShortcut("k", modifiers: [.command, .shift])
            .disabled(model.notices.isEmpty)
            Divider()
        }
        CommandMenu(lang.t("Go", "移動")) { Items(model: model, groups: Self.ways) }
        CommandMenu(lang.t("Session", "セッション")) { Items(model: model, groups: Self.session) }
        CommandMenu(lang.t("Split", "分割")) { Items(model: model, groups: Self.splits) }
        CommandMenu(lang.t("Machine", "マシン")) {
            MachineItems(model: model)
        }
        CommandGroup(replacing: .help) {
            Item(model: model, name: "help.keys")
            Item(model: model, name: "help.commands")
            // Only Vim's keyboard has the two.
            if model.desk.options.keyboard == .vim {
                Item(model: model, name: "help.here")
                Item(model: model, name: "line.open")
            }
            Divider()
            Item(model: model, name: "app.welcome")
        }
    }

    private func command(_ name: String) -> DeskCommand? {
        model.desk.commands.first { $0.name == name }
    }

    private func title(of name: String) -> String { command(name)?.title ?? "" }

    private func shortcut(of name: String) -> KeyboardShortcut? {
        command(name)?.keys.lazy.compactMap(MenuKey.shortcut).first
    }

    private static let views = [
        ["sidebar.toggle", "sidebar.focus", "sidebar.side"],
        ["agent.chat", "agent.steps", "agent.subagents", "diff.show", "file.tree"],
        ["page.open", "page.reload", "page.back", "page.forward", "page.phone"],
        ["hints.toggle", "text.wrap", "text.numbers", "app.theme"],
    ]

    private static let ways = [
        ["jump.back", "jump.forward", "session.alternate"],
        ["session.find", "session.overview", "waiting.next", "waiting.previous"],
        ["session.previous", "session.next"],
        ["tab.previous", "tab.next", "tab.first", "tab.last"],
    ]

    private static let session = [
        ["session.rename", "session.pin", "agent.model", "agent.compact", "agent.take_back"],
        ["agent.stop"],
        ["terminal.toggle", "terminal.kill"],
        ["session.close", "session.close_tree", "session.close_others"],
    ]

    private static let splits = [
        ["window.vsplit", "window.split", "window.split_alternate"],
        ["window.left", "window.down", "window.up", "window.right", "window.last"],
        [
            "window.exchange", "window.rotate_down", "window.rotate_up", "window.move_left",
            "window.move_down", "window.move_up", "window.move_right", "window.to_tab",
        ],
        [
            "window.equal", "window.zoom", "window.wider", "window.narrower", "window.taller",
            "window.shorter", "window.widest", "window.tallest",
        ],
        ["window.only", "tab.only", "tab.rename"],
    ]
}

/// Commands in groups, with a line after each.
private struct Items: View {
    let model: AppModel
    let groups: [[String]]

    var body: some View {
        ForEach(groups, id: \.self) { group in
            ForEach(group, id: \.self) { Item(model: model, name: $0) }
            if group != groups.last { Divider() }
        }
    }
}

/// One command of the desk as a menu item. A view of its own, as menu items
/// only follow the model's changes from inside a view.
private struct Item: View {
    let model: AppModel
    let name: String

    var body: some View {
        if let command = model.desk.commands.first(where: { $0.name == name }) {
            let shortcut = command.keys.lazy.compactMap(MenuKey.shortcut).first
            MenuButton(icon: command.icon, command.title) {
                model.settings = nil
                model.desk.run(name)
            }
            .keyboardShortcut(shortcut)
            // Keys a menu cannot run, but tell.
            .badge(
                shortcut == nil
                    ? command.shown.first.map {
                        Text(KeyText.words($0, model.language.resolved))
                    } : nil)
        }
    }
}

/// Reads the ⌘ keys the desk writes as Vim does: `<D-S-Left>`, `<D-{>`.
@MainActor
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
        // As it is in the table: macOS would put other signs in place of the
        // brackets on some keyboards.
        func shortcut(_ key: KeyEquivalent) -> KeyboardShortcut {
            KeyboardShortcut(key, modifiers: modifiers, localization: .custom)
        }
        if let key = named[rest.lowercased()] { return shortcut(key) }
        guard rest.count == 1, let character = rest.first else { return nil }
        // A menu says shift by itself.
        if character.isUppercase { modifiers.insert(.shift) }
        if !character.isLetter, let plain = LatinKeys.shared.plain(of: String(character)),
            plain != String(character)
        {
            modifiers.insert(.shift)
            return shortcut(KeyEquivalent(Character(plain)))
        }
        return shortcut(KeyEquivalent(Character(character.lowercased())))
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
