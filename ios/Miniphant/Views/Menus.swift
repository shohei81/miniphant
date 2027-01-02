import SwiftUI
import UIKit

/// What an attached keyboard's keys do, in the menu bar of an iPad and on the
/// list one sees while ⌘ is held: the keys and words of the Mac app
/// (docs/keys.md, *The standard keyboard*). A terminal has every other key.
struct Menus: Commands {
    let model: AppModel

    var body: some Commands {
        CommandGroup(replacing: .appSettings) {
            MenuItem(model: model, title: "Settings…", key: ",") {
                $0.show(.settings(.root))
            }
        }
        CommandGroup(replacing: .newItem) {
            MenuItem(
                model: model, title: "New session", key: "n", isOn: { !$0.coming.isEmpty }
            ) { $0.show(.newSession(machine: nil, folder: nil)) }
            MenuItem(
                model: model, title: "New terminal", key: "n", [.command, .option],
                isOn: \.canOpenTerminal
            ) { $0.newTerminal() }
        }
        CommandGroup(replacing: .saveItem) {
            // Always there, or the system's would close the app's window.
            MenuItem(model: model, title: "Close", key: "w") { $0.closeBeside() }
        }
        CommandMenu("Session") {
            MenuItem(
                model: model, title: "Conversation or terminal", key: "e", isOn: \.hasConversation
            ) { $0.toggleTerminal() }
            MenuItem(
                model: model, title: "Changes", key: "g", [.command, .shift], isOn: \.hasSession
            ) { $0.showChanges() }
            MenuItem(model: model, title: "Search", key: "f", isOn: \.canSearch) { $0.search() }
            MenuItem(model: model, title: "Find file", key: "p", isOn: \.hasSession) {
                $0.findFile()
            }
            Divider()
            MenuItem(model: model, title: "Open a page", key: "o", isOn: \.canOpenPage) {
                $0.choosePage()
            }
            MenuItem(
                model: model, title: "Reload the page", key: "r", isOn: { $0.pageInSight != nil }
            ) { $0.pageInSight?.reload() }
            MenuItem(
                model: model, title: "The page as on a phone or a computer", key: "r",
                [.command, .control], isOn: \.canReadPage
            ) { $0.turnPage() }
            MenuItem(
                model: model, title: "Tell the agent", key: "m", [.command, .option],
                isOn: \.canTellPage
            ) { $0.tellPage() }
        }
        CommandMenu("Go") {
            MenuItem(
                model: model, title: "Show or hide the list", key: "s", [.command, .control],
                isOn: { !$0.columns.isOne }
            ) { $0.toggleList() }
            Divider()
            MenuItem(model: model, title: "Back", key: "[", isOn: \.canGoBack) { $0.goBack() }
            MenuItem(
                model: model, title: "Forward in the page", key: "]", isOn: \.canGoForward
            ) { $0.goForward() }
            // What is being composed is the input method's to give up.
            MenuItem(
                model: model, title: "Back, one step", key: .escape, [],
                isOn: { !$0.writesInPage }
            ) {
                if (UIResponder.first as? any UITextInput)?.markedTextRange == nil { $0.escape() }
            }
            Divider()
            MenuItem(model: model, title: "Find session", key: "k") { $0.findSession() }
            MenuItem(
                model: model, title: "Next session that waits", key: "j",
                isOn: { !$0.waiting.isEmpty }
            ) { $0.nextWaiting() }
            MenuItem(
                model: model, title: "Previous session", key: .upArrow, [.command, .option],
                isOn: { !$0.listed.isEmpty }
            ) { $0.neighbour(-1) }
            MenuItem(
                model: model, title: "Next session", key: .downArrow, [.command, .option],
                isOn: { !$0.listed.isEmpty }
            ) { $0.neighbour(1) }
            Divider()
            MenuItem(
                model: model, title: "Go left", key: .leftArrow, [.command, .option],
                isOn: { $0.canGo(-1) }
            ) { $0.go(-1) }
            MenuItem(
                model: model, title: "Go right", key: .rightArrow, [.command, .option],
                isOn: { $0.canGo(1) }
            ) { $0.go(1) }
        }
    }
}

/// Takes the system's search in a text out of the menus before the app's own are
/// put in: it has keys of ours, and a menu with a key that is taken does not
/// appear at all. SwiftUI has no way to say so; its own delegate makes the menus.
final class MenuMaker: NSObject, UIApplicationDelegate {
    func application(
        _ app: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let name = #selector(UIResponder.buildMenu(with:))
        guard let delegate = app.delegate,
            let method = class_getInstanceMethod(type(of: delegate), name),
            method != class_getInstanceMethod(UIResponder.self, name)
        else { return true }
        typealias Build = @convention(c) (AnyObject, Selector, any UIMenuBuilder) -> Void
        let build = unsafeBitCast(method_getImplementation(method), to: Build.self)
        let clears: @convention(block) @MainActor (AnyObject, any UIMenuBuilder) -> Void = {
            $1.remove(menu: .find)
            build($0, name, $1)
        }
        method_setImplementation(method, imp_implementationWithBlock(clears))
        UIMenuSystem.main.setNeedsRebuild()
        return true
    }
}

/// A view of its own, as menu items only follow the model's changes from
/// inside a view.
private struct MenuItem: View {
    let model: AppModel
    let title: LocalizedStringKey
    let key: KeyEquivalent
    let modifiers: EventModifiers
    let isOn: @MainActor (AppModel) -> Bool
    let action: @MainActor (AppModel) -> Void
    /// How often it looked again.
    @ViewState private var looks = 0

    init(
        model: AppModel, title: LocalizedStringKey, key: KeyEquivalent,
        _ modifiers: EventModifiers = .command,
        isOn: @escaping @MainActor (AppModel) -> Bool = { _ in true },
        action: @escaping @MainActor (AppModel) -> Void
    ) {
        self.model = model
        self.title = title
        self.key = key
        self.modifiers = modifiers
        self.isOn = isOn
        self.action = action
    }

    var body: some View {
        Button(title) { action(model) }
            // As it is in the table, whatever the keyboard's layout.
            .keyboardShortcut(key, modifiers: modifiers, localization: .custom)
            .disabled(!isThere)
    }

    /// The menus draw an item while the model is still about to change, so it looks once
    /// more when the change is made.
    private var isThere: Bool {
        withObservationTracking {
            // Nothing is opened behind the lock, nor under a question.
            isOn(model) && model.active && model.card == nil
        } onChange: { [looks = $looks, seen = looks] in
            Task { @MainActor in
                if looks.wrappedValue == seen { looks.wrappedValue += 1 }
            }
        }
    }
}
