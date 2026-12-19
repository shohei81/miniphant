import AppKit
import LayoutRules
import SessionRules
import SwiftUI

@main
struct MiniphantApp: App {
    static let windowID = "main"

    /// Shows the main window again after it was closed; the scene keeps it.
    static func showWindow() {
        window?.makeKeyAndOrderFront(nil)
    }

    /// The main window, also while it is closed.
    static var window: NSWindow? {
        NSApp.windows.first { $0.identifier?.rawValue == windowID }
    }

    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @ViewState private var model = AppModel()

    var body: some Scene {
        Window("Miniphant", id: Self.windowID) {
            RootView(model: model)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(Size.window)
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button(model.language.resolved.localized("Settings…")) {
                    model.settings = model.settings ?? model.lastSettingsPage
                }
                .keyboardShortcut(",")
            }
            CommandGroup(replacing: .newItem) {
                Button(model.language.resolved.localized("New machine…")) { model.pairing = .add }
                    .keyboardShortcut("n")
                NewBotMenuItem(model: model)
            }
            CommandGroup(before: .sidebar) {
                Button(model.language.resolved.localized("Sessions")) { model.show(.sessions) }
                    .keyboardShortcut("1")
                Button(model.language.resolved.localized("Bots")) { model.show(.bots) }
                    .keyboardShortcut("2")
                Button(model.language.resolved.localized("Notifications")) { model.openInbox() }
                    .keyboardShortcut("3")
                Divider()
                SidebarMenuItem(model: model)
                Divider()
            }
            CommandGroup(after: .textEditing) {
                FindMenuItems(model: model)
            }
            // There is no help book; an empty Help menu would only show a dead item.
            CommandGroup(replacing: .help) {}
            CommandMenu(model.language.resolved.localized("Session")) {
                Button(model.language.resolved.localized("Show notifications")) {
                    model.openInbox()
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
                Divider()
                Button(model.language.resolved.localized("Previous session")) {
                    model.selectSession(offset: -1)
                }
                .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                Button(model.language.resolved.localized("Next session")) {
                    model.selectSession(offset: 1)
                }
                .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                Divider()
                PaneMenuItems(model: model)
                Divider()
                SessionViewMenuItems(model: model)
                Divider()
                Button(model.language.resolved.localized("Focus prompt")) { model.focusPrompt() }
                    .keyboardShortcut("l")
            }
            CommandMenu(model.language.resolved.localized("Bot")) {
                BotMenuItems(model: model)
            }
            CommandMenu(model.language.resolved.localized("Machine")) {
                MachineMenuItems(model: model)
            }
        }
    }
}

/// The window: the strip of its title bar, below it the sidebar and, beside
/// that, the pane of the chosen tab, all on the theme's one background. The
/// settings take the pane's place while open, and the sidebar stays:
/// choosing anything in it leaves them.
private struct RootView: View {
    @Bindable var model: AppModel

    var body: some View {
        Themed {
            Shell(model: model).environment(\.appLanguage, model.language.resolved)
        }
        #if DEBUG
            .onChange(of: model.selection, initial: true) { Snapshot.take(snapshotLabel) }
            .onChange(of: model.settings) { Snapshot.take(snapshotLabel) }
            .onAppear { Snapshot.tour(model) }
        #endif
        .sheet(item: $model.pairing) { request in
            PairingSheet(model: model, request: request)
        }
        .sheet(item: $model.botSheet) { request in
            if case .edit = request {
                BotSheet(model: model, request: request)
            } else {
                NewBotSheet(model: model, request: request)
            }
        }
        .sheet(item: $model.routines) { ref in
            RoutinesSheet(model: model, ref: ref)
        }
        .sheet(item: $model.renaming) { machine in
            RenameSheet(model: model, machine: machine)
        }
        .sheet(item: $model.removing) { machine in
            ConfirmSheet(
                title: "Remove “\(machine.name)”?",
                message:
                    "Its pairing link is deleted from the Keychain. To stop the hub from accepting the link, also run “mphd revoke” on that machine.",
                confirm: "Remove", destructive: true
            ) {
                model.remove(machine)
            }
        }
        .sheet(isPresented: $model.pairingPhone) {
            PhoneSheet(model: model)
        }
        .sheet(isPresented: $model.uninstallingHub) {
            ConfirmSheet(
                title: "Uninstall the hub?",
                message:
                    "The hub is stopped and taken off this Mac, with the mph and mphd commands if you installed them. Your bots, their conversations and everything else in \(model.localHub.homeName) stay.",
                confirm: "Uninstall", destructive: true
            ) {
                model.uninstallHub()
            }
        }
        .sheet(item: $model.relaying) { machine in
            RelaySheet(model: model, machine: machine)
        }
        .sheet(item: $model.checking) { machine in
            CheckSheet(machine: machine)
        }
        .sheet(isPresented: $model.changingHubRelay) {
            HubRelaySheet(model: model)
        }
        .sheet(item: $model.revoking) { device in
            ConfirmSheet(
                title: "Revoke “\(device.name)”?",
                message:
                    "The device can no longer reach the hub on this Mac, and its open connections are closed.",
                confirm: "Revoke", destructive: true
            ) {
                model.revoke(device)
            }
        }
        .sheet(item: $model.renamingDevice) { device in
            RenameDeviceSheet(model: model, device: device)
        }
        .sheet(item: $model.removingBot) { ref in
            ConfirmSheet(
                title: "Remove “\(title(of: ref))”?",
                message:
                    "The bot's instructions, memory, routines and conversation are deleted from its machine.",
                confirm: "Remove", destructive: true
            ) {
                model.removeBot(ref)
            }
        }
        .sheet(item: $model.resettingBot) { ref in
            ConfirmSheet(
                title: "Start a new conversation with “\(title(of: ref))”?",
                message:
                    "The conversation so far is cleared on every device. The bot keeps its memory.",
                confirm: "New conversation"
            ) {
                model.startNewChat(ref)
            }
        }
        .sheet(item: $model.forgettingBrowser) { ref in
            ConfirmSheet(
                title: "Forget the browser of “\(title(of: ref))”?",
                message:
                    "Its browser is closed and its profile deleted: the sites it was signed in to forget it.",
                confirm: "Forget", destructive: true
            ) {
                model.forgetBrowser(ref)
            }
        }
        .sheet(item: $model.addingKey) { request in
            AddKeySheet(request: request)
        }
        .sheet(item: $model.problemDetail) { ref in
            ProblemDetailSheet(model: model, ref: ref)
        }
        .sheet(item: $model.failure) { failure in
            FailureSheet(failure: failure)
        }
        .sheet(item: $model.memory) { ref in
            MemorySheet(model: model, ref: ref)
        }
        .sheet(item: $model.exporting) { request in
            ExportSheet(model: model, request: request)
        }
        .sheet(item: $model.importing) { request in
            ImportSheet(model: model, request: request)
        }
        .environment(\.appLanguage, model.language.resolved)
        .task { await model.start() }
        // A closed window keeps its views alive. The model is told, so the
        // pane can let go of its terminal until the window is back.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.willCloseNotification)) {
            if isMainWindow($0.object) { model.windowOpen = false }
        }
        .onReceive(
            NotificationCenter.default.publisher(for: NSWindow.didChangeOcclusionStateNotification)
        ) {
            if isMainWindow($0.object),
                ($0.object as? NSWindow)?.occlusionState.contains(.visible) == true
            {
                model.windowOpen = true
            }
        }
    }

    #if DEBUG
        private var snapshotLabel: String {
            if model.settings != nil { return "settings" }
            return switch model.selection {
            case .session: "session"
            case .bot: "bot"
            case .inbox: "inbox"
            case nil: model.tab.rawValue
            }
        }
    #endif

    private func title(of ref: BotRef) -> String {
        model.machine(id: ref.machine)?.bot(named: ref.bot)?.title ?? ref.bot
    }

    private func isMainWindow(_ object: Any?) -> Bool {
        (object as? NSWindow)?.identifier?.rawValue == MiniphantApp.windowID
    }
}

private struct Shell: View {
    let model: AppModel
    @Environment(\.theme) private var theme
    /// The width the user dragged the sidebar to, kept across launches.
    @AppStorage("sidebarWidth") private var sidebarWidth = Layout.sidebarDefault
    /// The sidebar's width when the drag began.
    @ViewState private var dragStart: Double?
    @ViewState private var windowWidth: CGFloat = .infinity
    /// Shown by the user while the window is too narrow for it by default.
    @ViewState private var openedNarrow = false

    var body: some View {
        let covered = model.settings != nil
        // Nothing that takes a click lies in the title bar, which keeps
        // clicks for moving the window, and in a window in the background
        // for bringing it forward.
        HStack(spacing: 0) {
            if model.sidebarHidden || (windowWidth < Size.sidebarFoldWidth && !openedNarrow) {
                // Folded: a strip that brings the sidebar back.
                VStack {
                    IconButton(
                        symbol: "sidebar.left",
                        label: model.language.resolved.localized("Show sidebar")
                    ) {
                        model.sidebarHidden = false
                        openedNarrow = windowWidth < Size.sidebarFoldWidth
                    }
                    .padding(.top, Size.header)
                    NotificationBellButton(model: model)
                    Spacer()
                }
                .frame(width: Size.sidebarStrip)
                .background(SidebarSurface())
                Line(vertical: true)
                    .ignoresSafeArea()
            } else {
                SidebarView(model: model)
                    .frame(width: sidebarWidth)
                    .background(SidebarSurface())
                Line(vertical: true)
                    .ignoresSafeArea()
                    .overlay {
                        // The hairline is grabbed across a few points.
                        Color.clear
                            .frame(width: Size.dividerGrip)
                            .contentShape(Rectangle())
                            .onHover { inside in
                                if inside {
                                    NSCursor.resizeLeftRight.push()
                                } else {
                                    NSCursor.pop()
                                }
                            }
                            .gesture(
                                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                                    .onChanged { drag in
                                        let start = dragStart ?? sidebarWidth
                                        dragStart = start
                                        sidebarWidth = Layout.sidebar(
                                            start + drag.translation.width)
                                    }
                                    .onEnded { _ in dragStart = nil }
                            )
                            .accessibilityHidden(true)
                    }
            }
            DetailView(model: model)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(theme.background)
        // What lies under the settings keeps its state, and is out of reach
        // of the pointer, the keyboard and VoiceOver meanwhile.
        .disabled(covered)
        .accessibilityHidden(covered)
        .overlay {
            if covered {
                SettingsView(model: model)
            }
        }
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: { width in
            windowWidth = width
            if width >= Size.sidebarFoldWidth { openedNarrow = false }
        }
        .frame(minWidth: Size.minWindow.width, minHeight: Size.minWindow.height)
        .background(WindowLook(background: theme.background))
    }
}

/// Gives the window the app's look: a transparent title bar without a
/// title, on the theme's opaque background.
struct WindowLook: NSViewRepresentable {
    let background: Color

    func makeNSView(context: Context) -> Probe {
        Probe()
    }

    func updateNSView(_ probe: Probe, context: Context) {
        probe.background = background
    }

    final class Probe: NSView {
        var background: Color? {
            didSet {
                if oldValue != background { applyBackground() }
            }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window else { return }
            if !window.titlebarAppearsTransparent { window.titlebarAppearsTransparent = true }
            if window.titleVisibility != .hidden { window.titleVisibility = .hidden }
            if !window.isOpaque { window.isOpaque = true }
            applyBackground()
        }

        private func applyBackground() {
            guard let window, let background else { return }
            let color = NSColor(background)
            if window.backgroundColor != color { window.backgroundColor = color }
        }
    }
}

/// A view, like `MachineMenuItems`, so it follows the model.
private struct NewBotMenuItem: View {
    let model: AppModel

    var body: some View {
        Button(model.language.resolved.localized("Import bot…")) { model.botSheet = .create }
            .keyboardShortcut("n", modifiers: [.command, .shift])
            .disabled(model.machinesForNewBot.isEmpty)
        Button(model.language.resolved.localized("Import from archive…")) { model.importBot() }
            .disabled(model.machinesForNewBot.isEmpty)
    }
}

/// Splitting, closing, focusing and resizing the panes of the Sessions tab,
/// with the keys the user's terminal configuration binds to them.
private struct PaneMenuItems: View {
    let model: AppModel

    var body: some View {
        item(model.language.resolved.localized("Split right"), .split(.right))
        item(model.language.resolved.localized("Split down"), .split(.down))
        item(model.language.resolved.localized("Close pane"), .close)
        Menu(model.language.resolved.localized("Select pane")) {
            item(model.language.resolved.localized("Previous pane"), .focus(.previous))
            item(model.language.resolved.localized("Next pane"), .focus(.next))
            Divider()
            item(model.language.resolved.localized("Pane above"), .focus(.toward(.up)))
            item(model.language.resolved.localized("Pane below"), .focus(.toward(.down)))
            item(model.language.resolved.localized("Pane on the left"), .focus(.toward(.left)))
            item(model.language.resolved.localized("Pane on the right"), .focus(.toward(.right)))
        }
        Menu(model.language.resolved.localized("Resize pane")) {
            item(model.language.resolved.localized("Share space evenly"), .equalize)
            Divider()
            item(model.language.resolved.localized("Move line up"), PaneKey.resize(.up))
            item(model.language.resolved.localized("Move line down"), PaneKey.resize(.down))
            item(model.language.resolved.localized("Move line left"), PaneKey.resize(.left))
            item(model.language.resolved.localized("Move line right"), PaneKey.resize(.right))
        }
    }

    private func item(_ title: String, _ command: PaneCommand) -> some View {
        Button(title) { model.perform(command) }
            .keyboardShortcut(PaneKey.shortcut(for: command))
            .disabled(!model.canPerform(command))
    }
}

/// Opens and closes the selected session's right pane, and opens a herdr
/// pane beside it.
private struct SessionViewMenuItems: View {
    let model: AppModel

    var body: some View {
        let ref = !model.showingInbox && model.tab == .sessions ? model.session : nil
        Button(
            ref.map { model.pane(of: $0).open } == true
                ? model.language.resolved.localized("Hide pane")
                : model.language.resolved.localized("Show pane")
        ) {
            model.togglePane()
        }
        .keyboardShortcut("t", modifiers: [.command, .shift])
        .disabled(ref == nil)
        Button(model.language.resolved.localized("Open a new herdr pane")) { model.openHerdrPane() }
            .disabled(!model.canOpenHerdrPane)
    }
}

/// Find searches what the pane shows, a session's text or a conversation;
/// finding a session by its name is a search of the sidebar.
private struct FindMenuItems: View {
    let model: AppModel

    var body: some View {
        Group {
            Button(model.language.resolved.localized("Find…")) { model.find(.open) }
                .keyboardShortcut("f")
            Button(model.language.resolved.localized("Find next")) { model.find(.next) }
                .keyboardShortcut("g")
            Button(model.language.resolved.localized("Find previous")) { model.find(.previous) }
                .keyboardShortcut("g", modifiers: [.command, .shift])
        }
        .disabled(!model.canFind)
        Divider()
        Button(model.language.resolved.localized("Find session…")) { model.focusSearch() }
            .keyboardShortcut("f", modifiers: [.command, .shift])
    }
}

private struct SidebarMenuItem: View {
    let model: AppModel

    var body: some View {
        Button(
            model.sidebarHidden
                ? model.language.resolved.localized("Show sidebar")
                : model.language.resolved.localized("Hide sidebar")
        ) {
            model.sidebarHidden.toggle()
        }
        .keyboardShortcut("s", modifiers: [.command, .control])
    }
}

/// Acts on the bot the Bots tab shows: what the buttons of its header and
/// its More menu do, where the keyboard and VoiceOver reach them too.
private struct BotMenuItems: View {
    let model: AppModel

    var body: some View {
        let machine =
            !model.showingInbox && model.tab == .bots
            ? model.bot.flatMap { model.machine(id: $0.machine) } : nil
        let ref = model.bot.flatMap { ref in machine?.bot(named: ref.bot) == nil ? nil : ref }
        let onCall = ref != nil && model.call.map { $0.ref == ref && $0.isUp } == true
        let canChange = ref != nil && machine?.control == true
        Button(
            onCall
                ? model.language.resolved.localized("End call")
                : model.language.resolved.localized("Call")
        ) {
            guard let ref else { return }
            if onCall {
                model.endCall()
            } else {
                model.startCall(ref)
            }
        }
        .disabled(!canChange || machine?.state != .connected)
        Button(model.language.resolved.localized("Routines…")) { model.routines = ref }
            .disabled(ref == nil)
        Button(model.language.resolved.localized("Memory…")) { model.memory = ref }
            .disabled(ref == nil)
        Button(model.language.resolved.localized("Export…")) {
            if let ref { model.exportBot(ref) }
        }
        .disabled(ref == nil)
        Divider()
        Group {
            Button(model.language.resolved.localized("Edit…")) {
                model.botSheet = ref.map(AppModel.BotSheetRequest.edit)
            }
            Button(model.language.resolved.localized("New conversation…")) {
                model.resettingBot = ref
            }
            Divider()
            Button(model.language.resolved.localized("Remove…")) { model.removingBot = ref }
        }
        .disabled(!canChange)
    }
}

/// Acts on the machine of the selected session or bot; every machine also has these
/// in its sidebar context menu. A view, because menu items only follow the
/// model's changes from inside a view body.
private struct MachineMenuItems: View {
    let model: AppModel

    var body: some View {
        Group {
            Button(model.language.resolved.localized("Check connection…")) {
                model.checking = model.selectedMachine
            }
            .disabled(model.selectedMachine?.isLocal != false)
            Button(model.language.resolved.localized("Rename…")) {
                model.renaming = model.selectedMachine
            }
            Button(model.language.resolved.localized("Pair again…")) {
                if let machine = model.selectedMachine { model.pairAgain(machine) }
            }
            Button(model.language.resolved.localized("Voice…")) {
                model.showVoiceSettings(for: model.selectedMachine)
            }
            .disabled(model.selectedMachine?.canChangeVoice != true)
            Button(model.language.resolved.localized("Relay…")) {
                model.relaying = model.selectedMachine
            }
            .disabled(model.selectedMachine?.isLocal != false)
            Divider()
            Button(model.language.resolved.localized("Remove…")) {
                model.removing = model.selectedMachine
            }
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
