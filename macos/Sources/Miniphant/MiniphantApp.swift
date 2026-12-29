import AppKit
import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

@main
enum Start {
    @MainActor
    static func main() {
        MovingIn.run()
        MiniphantApp.main()
    }
}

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
        .commands { Menus(model: model) }
    }
}

/// The window: the sidebar and, beside it, the windows, all on the theme's
/// one background. The settings lie over them as a sheet.
private struct RootView: View {
    @Bindable var model: AppModel

    var body: some View {
        let lang = model.language.resolved
        Themed {
            Shell(model: model)
        }
        .sheet(item: $model.newer) { newer in
            NewerSheet(newer: newer, hub: model.localHub.isInstalled) { model.open(newer) }
        }
        .sheet(item: $model.renaming) { RenameSheet(model: model, what: $0) }
        .sheet(item: $model.removing) { device in
            let stays = device.staysWithOthers
            ConfirmSheet(
                title: stays
                    ? lang.t(
                        "Remove “\(device.name)” from this Mac?",
                        "「\(device.name)」をこのMacから外しますか？")
                    : lang.t("Remove “\(device.name)”?", "「\(device.name)」を削除しますか？"),
                message: device.removal(shows: model.shows(device), japanese: lang == .ja),
                confirm: stays ? lang.t("Remove", "外す") : lang.t("Remove", "削除"),
                destructive: true
            ) {
                model.remove(device)
            }
        }
        .sheet(item: $model.ending) { EndingSheet(model: model, ending: $0) }
        .sheet(isPresented: $model.uninstallingHub) {
            UninstallSheet(model: model)
        }
        .sheet(item: $model.checking) { machine in
            CheckSheet(model: model, machine: machine)
        }
        .sheet(item: $model.revoking) { revocation in
            let (name, machine) = (revocation.device.name, revocation.use.machine.name)
            ConfirmSheet(
                title: lang.t(
                    "Take \(machine) away from “\(name)”?", "「\(name)」が\(machine)を使えないようにしますか？"),
                message: lang.t(
                    "It can no longer reach the sessions there, and what it has open is closed.",
                    "このデバイスからセッションに接続できなくなり、開いている接続も閉じられます。"),
                confirm: lang.t("Take away", "許可を取り消す"), destructive: true
            ) {
                model.revoke(revocation)
            }
        }
        .sheet(item: $model.failure) { failure in
            FailureSheet(failure: failure)
        }
        .environment(
            \.openURL, OpenURLAction { WebLink.allows($0) ? .systemAction : .discarded }
        )
        .environment(\.appLanguage, lang)
        .task { await model.start() }
        .task(id: model.windowShown) { await model.keepTime() }
        .onOpenURL { model.open($0) }
        .onReceive(
            NotificationCenter.default.publisher(for: NSWindow.didChangeOcclusionStateNotification)
        ) {
            if isMainWindow($0.object), let window = $0.object as? NSWindow {
                model.windowShown = window.occlusionState.contains(.visible)
            }
        }
        // A sheet had the keyboard; what had it before has it again.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didEndSheetNotification)) {
            if isMainWindow($0.object) { model.desk.placeKeyboard() }
        }
    }

    private func isMainWindow(_ object: Any?) -> Bool {
        (object as? NSWindow)?.identifier?.rawValue == MiniphantApp.windowID
    }
}

private struct Shell: View {
    let model: AppModel
    @Environment(\.theme) private var theme
    /// The width the user dragged the sidebar to, kept across launches.
    @AppStorage("sidebarWidth") private var sidebarWidth = LayoutRules.Layout.sidebarDefault
    /// The sidebar's width when the drag began.
    @ViewState private var dragStart: Double?

    var body: some View {
        let desk = model.desk
        let sheet = desk.shown.sheet
        let request = desk.shown.request
        let asks = desk.shown.asks
        let setUp = model.agents.setUp
        // What came up by itself stands over everything.
        let asked = request != nil || asks != nil
        let covered = model.settings != nil || sheet != nil || asked || setUp != nil
        let cardMove = desk.cardMove.flatMap { $0.window == nil ? $0 : nil }
        let sidebar = desk.shown.sidebar
        let atLeft = sidebar.visible && !sidebar.right
        HStack(spacing: 0) {
            if atLeft {
                SidebarView(model: model)
                    .frame(width: sidebarWidth)
                edge
            }
            // Right of the sidebar the windows reach to the top: the window is
            // moved by the strip over the sidebar. Without it there they leave
            // the title bar to the window's own buttons.
            WindowsView(model: model)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .padding(.top, atLeft ? 0 : Size.strip - Size.titleBar)
                .ignoresSafeArea(edges: atLeft ? .top : [])
            if sidebar.visible, sidebar.right {
                edge
                SidebarView(model: model)
                    .frame(width: sidebarWidth)
            }
        }
        .overlay(alignment: sidebar.right ? .topTrailing : .topLeading) {
            if !sidebar.visible {
                ShowSidebarButton(model: model, right: sidebar.right)
                    .padding(sidebar.right ? .trailing : .leading, sidebar.right ? Space.x8 : 84)
                    .frame(height: Size.strip)
                    .ignoresSafeArea()
            }
        }
        .overlay {
            if let picker = desk.shown.picker, picker.window == nil {
                WindowPicker(model: model, picker: picker).ignoresSafeArea()
            }
        }
        // What lies under the settings keeps its state, and is out of reach
        // of the pointer, the keyboard and VoiceOver meanwhile. That is in
        // the middle of the window, title bar and all.
        .disabled(covered)
        .accessibilityHidden(covered)
        .overlay {
            Scrim(shown: sheet != nil) { desk.click(.away) }
            if case .invite(let invite) = sheet {
                GeometryReader { window in
                    InviteSheetView(
                        sheet: invite,
                        isThisMac: invite.machine == model.localConnection?.name,
                        room: window.size.height
                    ) { desk.click(.sheet(action: $0)) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .ignoresSafeArea()
            }
            if case .end(let ending) = sheet {
                AskCardView(card: ending, move: cardMove) {
                    desk.click(.sheet(action: .close))
                } answer: {
                    desk.click(.sheet(action: .answer(index: UInt32($0))))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea()
            }
        }
        .overlay {
            if model.settings != nil {
                SettingsView(model: model)
                    .disabled(asked || setUp != nil)
                    .accessibilityHidden(asked || setUp != nil)
                    .ignoresSafeArea()
            }
        }
        .overlay {
            if let setUp {
                SetUpView(model: model, setUp: setUp)
                    .disabled(asked)
                    .ignoresSafeArea()
            }
        }
        .overlay {
            // It is answered, not put away.
            Scrim(shown: asked) {}
            if let request {
                RequestCardView(card: request, move: cardMove) { answer in
                    // To the request the button was drawn for.
                    desk.click(.request(hub: request.hub, id: request.id, answer: answer))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea()
            } else if let asks {
                AskCardView(card: asks, move: cardMove) { desk.click(.answer(index: UInt32($0))) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .ignoresSafeArea()
            }
        }
        .frame(minWidth: Size.minWindow.width, minHeight: Size.minWindow.height)
        .background(
            WindowLook(
                background: theme.background, dark: theme.isDark, ground: Look.shared.ground)
        )
        #if PICTURES
            .background(PictureStage(model: model))
        #endif
    }

    /// Between the sidebar and the windows.
    private var edge: some View {
        Line(vertical: true)
            // As the line under the head of a window that has the keyboard.
            .overlay {
                if model.desk.shown.sidebar.focused { theme.accent.frame(width: 1) }
            }
            .ignoresSafeArea()
            .overlay { grip }
    }

    /// The sidebar's hairline, grabbed across a few points.
    private var grip: some View {
        Color.clear
            .frame(width: Size.dividerGrip)
            .contentShape(Rectangle())
            .background(ResizeCursor(upright: true))
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let start = dragStart ?? sidebarWidth
                        dragStart = start
                        let wider = drag.translation.width
                        sidebarWidth = LayoutRules.Layout.sidebar(
                            start + (model.desk.shown.sidebar.right ? -wider : wider))
                    }
                    .onEnded { _ in dragStart = nil }
            )
            .accessibilityHidden(true)
    }
}

/// Brings the hidden sidebar back, from the corner of the window it stands in,
/// and says that a session waits in it.
private struct ShowSidebarButton: View {
    let model: AppModel
    let right: Bool
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        let waiting = model.waiting
        let words =
            waiting == 0
            ? lang.t("Show sidebar", "サイドバーを表示")
            : lang.t("Show sidebar", "サイドバーを表示") + " · "
                + lang.t(
                    waiting == 1
                        ? "1 session waits for you" : "\(waiting) sessions wait for you",
                    "\(waiting)セッションが回答待ちです")
        Button {
            model.desk.run("sidebar.toggle")
        } label: {
            Icon(right ? .sidebarRight : .sidebar)
        }
        .buttonStyle(IconButtonStyle(on: false))
        .focusable(false)
        .overlay(alignment: .topTrailing) {
            if waiting > 0 {
                Circle()
                    .fill(theme.attention)
                    .frame(width: Size.mark, height: Size.mark)
                    .padding(Space.x2)
                    .background(theme.background, in: Circle())
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .help(
            [words, model.desk.keys(of: "sidebar.toggle")].compactMap { $0 }.joined(separator: "  ")
        )
        .accessibilityLabel(words)
    }
}

/// The dark over what lies under a sheet, which takes the clicks beside it. Over the
/// windows it is always there, shown or not: after the sheet that lets a phone in,
/// SwiftUI kept the clicks from the windows for one that was removed.
struct Scrim: View {
    var shown = true
    let onAway: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Color.black.opacity(theme.isDark ? Strength.scrimDark : Strength.scrim)
            .ignoresSafeArea()
            .contentShape(Rectangle())
            .onTapGesture(perform: onAway)
            .opacity(shown ? 1 : 0)
            .allowsHitTesting(shown)
            .accessibilityHidden(true)
    }
}

/// Gives the window the app's look: one ground for everything in it, the
/// title bar included, that lets as much of the desktop through as the
/// user's terminal does.
struct WindowLook: NSViewRepresentable {
    let background: Color
    /// Menus, scrollers and carets go with the colours, whatever appearance
    /// the system has.
    let dark: Bool
    let ground: Look.Ground

    func makeNSView(context: Context) -> Probe {
        Probe()
    }

    func updateNSView(_ probe: Probe, context: Context) {
        probe.look = self
    }

    final class Probe: NSView {
        var look: WindowLook? {
            didSet { if oldValue != look { apply() } }
        }
        /// What is behind the window was blurred, which has to be undone.
        private var blurred = false

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
            NotificationCenter.default.removeObserver(self)
            guard let window else { return }
            placeButtons()
            // The system puts its buttons back whenever it lays out the frame.
            var watched: [(NSNotification.Name, Any)] = [
                NSWindow.didResizeNotification, NSWindow.didBecomeKeyNotification,
                NSWindow.didResignKeyNotification, NSWindow.didExitFullScreenNotification,
            ].map { ($0, window) }
            if let close = window.standardWindowButton(.closeButton),
                let bar = close.superview?.superview
            {
                for view in [close, bar] {
                    view.postsFrameChangedNotifications = true
                    watched.append((NSView.frameDidChangeNotification, view))
                }
            }
            for (name, object) in watched {
                NotificationCenter.default.addObserver(
                    self, selector: #selector(placeButtons), name: name, object: object)
            }
        }

        /// Close, minimize and zoom stand in the middle of the strip over the
        /// sidebar, on the rail of its rows.
        @objc private func placeButtons() {
            guard let window, !window.styleMask.contains(.fullScreen),
                let close = window.standardWindowButton(.closeButton),
                let bar = close.superview?.superview
            else { return }
            let strip = NSRect(
                x: bar.frame.minX, y: window.frame.height - Size.strip, width: bar.frame.width,
                height: Size.strip)
            if bar.frame != strip { bar.frame = strip }
            for (index, kind) in [
                NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton,
            ].enumerated() {
                guard let button = window.standardWindowButton(kind) else { continue }
                let origin = NSPoint(
                    x: Space.x18 + CGFloat(index) * Space.x20,
                    y: (Size.strip - button.frame.height) / 2)
                if button.frame.origin != origin { button.setFrameOrigin(origin) }
            }
        }

        private func apply() {
            guard let window, let look else { return }
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.appearance = NSAppearance(named: look.dark ? .darkAqua : .aqua)
            window.isOpaque = look.ground.opacity >= 1
            window.backgroundColor = NSColor(look.background)
                .withAlphaComponent(look.ground.opacity)
            if look.ground.blur > 0 || blurred, look.ground.opacity < 1 {
                GhosttyRuntime.shared?.blur(behind: window)
                blurred = look.ground.blur > 0
            }
            placeButtons()
        }
    }
}

extension WindowLook: Equatable {}

final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Every button of the settings and the sheets can be reached with Tab
    /// and pressed with Space, whatever the system's Keyboard settings say.
    func applicationWillFinishLaunching(_ notification: Notification) {
        var arguments = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
        arguments["AppleKeyboardUIMode"] = 3
        UserDefaults.standard.setVolatileDomain(arguments, forName: UserDefaults.argumentDomain)
    }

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
