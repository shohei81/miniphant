import AppKit
import SwiftUI

@main
struct MiniphantApp: App {
    static let windowID = "main"

    /// Shows the main window again after it was closed; the scene keeps it.
    static func showWindow() {
        NSApp.windows.first { $0.identifier?.rawValue == windowID }?.makeKeyAndOrderFront(nil)
    }

    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @ViewState private var model = AppModel()

    var body: some Scene {
        Window("Miniphant", id: Self.windowID) {
            RootView(model: model)
        }
        .defaultSize(width: 1120, height: 720)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Machine…") { model.pairing = .add }
                    .keyboardShortcut("n")
            }
            CommandGroup(after: .textEditing) {
                Button("Find Session…") { model.focusSearch() }
                    .keyboardShortcut("f")
            }
            // There is no help book; an empty Help menu would only show a dead item.
            CommandGroup(replacing: .help) {}
            CommandMenu("Session") {
                Button("Show Inbox") { model.selection = .inbox }
                    .keyboardShortcut("i", modifiers: [.command, .shift])
                Divider()
                Button("Previous Session") { model.selectSession(offset: -1) }
                    .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                Button("Next Session") { model.selectSession(offset: 1) }
                    .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                Divider()
                Button("Focus Prompt") { model.focusPrompt() }
                    .keyboardShortcut("l")
            }
            CommandMenu("Machine") {
                MachineMenuItems(model: model)
            }
        }
    }
}

private struct RootView: View {
    @Bindable var model: AppModel

    var body: some View {
        NavigationSplitView {
            SidebarView(model: model)
                .navigationSplitViewColumnWidth(min: 220, ideal: 280, max: 440)
        } detail: {
            DetailView(model: model)
        }
        .sheet(item: $model.pairing) { request in
            PairingSheet(model: model, request: request)
        }
        .frame(minWidth: 720, minHeight: 420)
        // A closed window keeps its views alive. The model is told, so the
        // detail pane can let go of its terminal until the window is back.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.willCloseNotification)) {
            if isMainWindow($0.object) { model.windowOpen = false }
        }
        .onReceive(
            NotificationCenter.default.publisher(for: NSWindow.didChangeOcclusionStateNotification)
        ) {
            if isMainWindow($0.object), ($0.object as? NSWindow)?.occlusionState.contains(.visible) == true {
                model.windowOpen = true
            }
        }
    }

    private func isMainWindow(_ object: Any?) -> Bool {
        (object as? NSWindow)?.identifier?.rawValue == MiniphantApp.windowID
    }
}

/// Acts on the machine of the selected session; every machine also has these
/// in its sidebar context menu. A view, because menu items only follow the
/// model's changes from inside a view body.
private struct MachineMenuItems: View {
    let model: AppModel

    var body: some View {
        Group {
            Button("Rename…") { model.renaming = model.selectedMachine }
            Button("Pair Again…") {
                model.pairing = model.selectedMachine.map(AppModel.PairingRequest.repair)
            }
            Divider()
            Button("Remove…") { model.removing = model.selectedMachine }
        }
        .disabled(model.selectedMachine == nil)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Closing the window leaves the app running in the Dock, so a session
    /// that starts waiting for the user still raises a notification.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    /// A Dock click brings the closed window back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows { MiniphantApp.showWindow() }
        return false
    }
}
