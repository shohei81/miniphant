import AppKit
import HubSession
import LayoutRules
import MphantFFI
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
        .sheet(item: $model.renaming) { machine in
            RenameSheet(model: model, machine: machine)
        }
        .sheet(item: $model.removing) { machine in
            ConfirmSheet(
                title: lang.t("Remove “\(machine.name)”?", "「\(machine.name)」を削除しますか？"),
                message: lang.t(
                    "Its sessions go on. Only this Mac forgets it; there, this Mac stays among the devices until it is removed.",
                    "セッションは続きます。このMacの登録だけが消えます。接続先のデバイス一覧からは、別途削除してください。"),
                confirm: lang.t("Remove", "削除"), destructive: true
            ) {
                model.remove(machine)
            }
        }
        .sheet(isPresented: $model.uninstallingHub) {
            UninstallSheet(model: model)
        }
        .sheet(item: $model.checking) { machine in
            CheckSheet(model: model, machine: machine)
        }
        .sheet(item: $model.revoking) { revocation in
            let name = revocation.device.name
            let machines = revocation.machines.map(\.name).joined(separator: ", ")
            ConfirmSheet(
                title: lang.t(
                    "Remove “\(name)” from \(machines)?", "\(machines)から「\(name)」を削除しますか？"),
                message: lang.t(
                    "It can no longer reach the sessions there, and what it has open is closed.",
                    "このデバイスからセッションに接続できなくなり、開いている接続も閉じられます。"),
                confirm: lang.t("Remove", "削除"), destructive: true
            ) {
                model.revoke(revocation)
            }
        }
        .sheet(item: $model.renamingDevice) { device in
            RenameDeviceSheet(model: model, device: device)
        }
        .sheet(item: $model.failure) { failure in
            FailureSheet(failure: failure)
        }
        .environment(
            \.openURL, OpenURLAction { WebLink.allows($0) ? .systemAction : .discarded }
        )
        .environment(\.appLanguage, lang)
        .environment(\.themes, Look.shared.themes)
        .task { await model.start() }
        .onOpenURL { model.open($0) }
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
        let covered = model.settings != nil || sheet != nil || request != nil
        let sidebar = model.desk.shown.sidebar.visible
        HStack(spacing: 0) {
            if sidebar {
                SidebarView(model: model)
                    .frame(width: sidebarWidth)
                Line(vertical: true)
                    .ignoresSafeArea()
                    .overlay { grip }
            }
            // Beside the sidebar the windows reach to the top: the window is
            // moved by the strip over the sidebar. Without it they leave the
            // title bar to the window's own buttons.
            WindowsView(model: model)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .padding(.top, sidebar ? 0 : Size.strip - Size.titleBar)
                .ignoresSafeArea(edges: sidebar ? .top : [])
        }
        .overlay {
            if let picker = desk.shown.picker {
                DeskPickerView(
                    picker: picker, onType: desk.typed,
                    onPick: { desk.click(.pick(index: UInt32($0))) },
                    onAway: { desk.click(.away) },
                    onConnect: { desk.click(.connect(answer: $0)) }
                )
                .ignoresSafeArea()
            }
        }
        // What lies under the settings keeps its state, and is out of reach
        // of the pointer, the keyboard and VoiceOver meanwhile. That is in
        // the middle of the window, title bar and all.
        .disabled(covered)
        .accessibilityHidden(covered)
        .overlay {
            if case .invite(let invite) = sheet {
                Scrim { desk.click(.away) }
                InviteSheetView(
                    sheet: invite,
                    relay: invite.machine == model.localConnection?.name
                        ? model.localHub.relay : nil
                ) { desk.click(.sheet(action: $0)) }
                .task { await model.localHub.loadRelay() }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea()
            }
        }
        .overlay {
            if model.settings != nil {
                SettingsView(model: model)
                    .disabled(request != nil)
                    .accessibilityHidden(request != nil)
                    .ignoresSafeArea()
            }
        }
        .overlay {
            if let request {
                // It is answered, not put away.
                Scrim {}
                RequestCardView(card: request) { answer in
                    // To the request the button was drawn for.
                    desk.click(.request(hub: request.hub, id: request.id, answer: answer))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea()
            }
        }
        .frame(minWidth: Size.minWindow.width, minHeight: Size.minWindow.height)
        .background(
            WindowLook(
                background: theme.background, dark: theme.isDark, ground: Look.shared.ground))
    }

    /// The sidebar's hairline, grabbed across a few points.
    private var grip: some View {
        Color.clear
            .frame(width: Size.dividerGrip)
            .contentShape(Rectangle())
            .onHover { inside in
                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
            }
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let start = dragStart ?? sidebarWidth
                        dragStart = start
                        sidebarWidth = LayoutRules.Layout.sidebar(start + drag.translation.width)
                    }
                    .onEnded { _ in dragStart = nil }
            )
            .accessibilityHidden(true)
    }
}

/// The dark over what lies under a sheet, which takes the clicks beside it.
struct Scrim: View {
    let onAway: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Color.black.opacity(theme.isDark ? Strength.scrimDark : Strength.scrim)
            .ignoresSafeArea()
            .contentShape(Rectangle())
            .onTapGesture(perform: onAway)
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
    let ground: GhosttyRuntime.Ground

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

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
            NotificationCenter.default.removeObserver(self)
            guard let window else { return }
            // The system puts its buttons back whenever it lays out the frame.
            for name in [
                NSWindow.didResizeNotification, NSWindow.didBecomeKeyNotification,
                NSWindow.didResignKeyNotification, NSWindow.didExitFullScreenNotification,
            ] {
                NotificationCenter.default.addObserver(
                    self, selector: #selector(placeButtons), name: name, object: window)
            }
            placeButtons()
        }

        /// Close, minimize and zoom stand in the middle of the strip over the
        /// sidebar, on the rail of its rows.
        @objc private func placeButtons() {
            guard let window, !window.styleMask.contains(.fullScreen),
                let close = window.standardWindowButton(.closeButton),
                let bar = close.superview?.superview
            else { return }
            bar.frame = NSRect(
                x: bar.frame.minX, y: window.frame.height - Size.strip, width: bar.frame.width,
                height: Size.strip)
            for (index, kind) in [
                NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton,
            ].enumerated() {
                guard let button = window.standardWindowButton(kind) else { continue }
                button.setFrameOrigin(
                    NSPoint(
                        x: Space.x18 + CGFloat(index) * Space.x20,
                        y: (Size.strip - button.frame.height) / 2))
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
            if look.ground.blurred, look.ground.opacity < 1 {
                GhosttyRuntime.shared?.blur(behind: window)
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
