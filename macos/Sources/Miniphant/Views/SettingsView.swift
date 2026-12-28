import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// The app's settings: a sheet over the window, on a scrim, with the pages at
/// the left and the rows of the chosen one at the right. `j` and `k` move in
/// the one that has the keyboard, Tab goes to the other, Esc closes what is
/// open and in the end the settings. What was on show under them stays as it
/// was, and they open again on the page they were left on.
struct SettingsView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let page = model.settings ?? .general
        let shape = RoundedRectangle(cornerRadius: Radius.panel)
        ZStack {
            // Colours that are tried out are to be seen as they are.
            Scrim {}.opacity(model.settingsRows.previews ? 0 : 1)
            HStack(alignment: .top, spacing: 0) {
                pages(page)
                Line(vertical: true)
                VStack(alignment: .leading, spacing: 0) {
                    head(page)
                    if let broken = model.desk.settings.broken, model.settingsDetail == nil,
                        writesFile(page)
                    {
                        Wrong(text: broken) { model.desk.openConfig() }
                    }
                    RowPageView(page: model.settingsRows, active: model.settingsInPage)
                        // Every page begins at its top.
                        .id("\(page) \(String(describing: model.settingsDetail))")
                }
                .padding(.leading, Space.x24)
                .padding(.trailing, Space.x24)
            }
            .frame(
                maxWidth: Size.settingsSheet.width, maxHeight: Size.settingsSheet.height
            )
            .background(theme.raised, in: shape)
            .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
            .clipShape(shape)
            .shadow(color: .black.opacity(theme.isDark ? 0.45 : 0.16), radius: 30, y: 16)
            .padding(Space.x24)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(lang.t("Settings", "設定"))
        }
        // Cmd-W closes the settings rather than the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button(lang.t("Close settings", "設定を閉じる")) { model.settings = nil }
                .keyboardShortcut("w")
                .opacity(0)
                .accessibilityHidden(true)
        }
        // Whatever had the keyboard under the settings lets go of it.
        .onAppear { MiniphantApp.window?.makeFirstResponder(model.desk.keyboard) }
        .onChange(of: page, initial: true) {
            if page == .agents { model.machines.forEach(model.agents.load) }
        }
        .task(id: "\(page) \(String(describing: model.settingsDetail)) \(model.windowShown)") {
            await model.watchSettings(page)
        }
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in
            Task { await model.refreshNotificationPermission() }
        }
    }

    private func title(_ page: AppModel.SettingsPage) -> String {
        model.desk.settings.pages.first { $0.id == page.rawValue }?.title ?? page.rawValue
    }

    private func writesFile(_ page: AppModel.SettingsPage) -> Bool {
        model.desk.settings.pages.first { $0.id == page.rawValue }?.groups.isEmpty == false
    }

    private func pages(_ page: AppModel.SettingsPage) -> some View {
        VStack(spacing: 0) {
            ForEach(AppModel.SettingsPage.allCases) { item in
                NavRow(
                    icon: model.desk.settings.pages.first { $0.id == item.rawValue }?.icon ?? "",
                    title: title(item), selected: item == page,
                    here: item == page && !model.settingsInPage
                ) {
                    model.settings = item
                    // Again on a page that leads to another goes back to it.
                    if model.settingsDetail != nil { model.showSettings(item, detail: nil) }
                    model.settingsInPage = false
                }
                .focusable(false)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.x10)
        .padding(.vertical, Space.x16)
        .frame(width: Size.settingsList)
    }

    private func head(_ page: AppModel.SettingsPage) -> some View {
        HStack(spacing: Space.x6) {
            if let detail = model.settingsDetail, detail != .importing {
                Button {
                    model.showSettings(page, detail: nil)
                } label: {
                    Icon(.chevronLeft, size: Size.largeIcon)
                }
                .buttonStyle(IconButtonStyle(on: false))
                .focusable(false)
                .help(lang.t("Back", "戻る"))
                .accessibilityLabel(lang.t("Back", "戻る"))
                .padding(.leading, -Space.x8)
            }
            Text(heading(page))
                .text(.title, .semibold)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            Button {
                model.settings = nil
            } label: {
                Icon(.x, size: Size.largeIcon)
            }
            .buttonStyle(IconButtonStyle(on: false))
            .focusable(false)
            .help(lang.t("Close settings", "設定を閉じる"))
            .accessibilityLabel(lang.t("Close settings", "設定を閉じる"))
            .padding(.trailing, -Space.x8)
        }
        .frame(height: Size.iconButton)
        .padding(.top, Space.x18)
        .padding(.bottom, Space.x4)
    }

    private func heading(_ page: AppModel.SettingsPage) -> String {
        switch model.settingsDetail {
        case .importing?: model.desk.importSheet?.title ?? ""
        case .reach?: lang.t("Use from anywhere", "どこからでも使う")
        case .device(let id)?: model.devices.first { $0.id == id }?.name ?? ""
        case nil: title(page)
        }
    }

    /// The configuration file cannot be read, so nothing can be written.
    private struct Wrong: View {
        let text: String
        let open: () -> Void
        @Environment(\.appLanguage) private var lang
        @Environment(\.theme) private var theme

        var body: some View {
            HStack(spacing: Space.x12) {
                Icon(.circleAlert).foregroundStyle(theme.danger)
                Text(text)
                    .text(.body)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button(lang.t("Open", "開く"), action: open)
                    .buttonStyle(.pill(raised: true))
                    .focusable(false)
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x12)
            .background(theme.removedLine, in: RoundedRectangle(cornerRadius: Radius.panel))
            .padding(.top, Space.x16)
        }
    }
}

extension AppModel {
    /// A key while the settings are open. All of them stay there.
    func settingsKey(_ key: DeskKey) {
        if key.code == .esc, settingsRows.open == nil, settingsRows.awaiting == nil {
            if let detail = settingsDetail, detail != .importing {
                showSettings(settings ?? .devices, detail: nil)
            } else {
                settings = nil
            }
            return
        }
        if key.code == .tab, settingsRows.open == nil, settingsRows.awaiting == nil {
            settingsInPage.toggle()
            return
        }
        if settingsInPage {
            // Left of a row that has nothing there are the pages.
            if !settingsRows.press(key), key.code == .char("h") || key.code == .left {
                settingsInPage = false
            }
            return
        }
        let pages = SettingsPage.allCases
        guard let page = settings, let at = pages.firstIndex(of: page) else { return }
        switch (key.code, key.ctrl) {
        case (.char("j"), _), (.down, _), (.char("n"), true):
            settings = pages[min(at + 1, pages.count - 1)]
        case (.char("k"), _), (.up, _), (.char("p"), true): settings = pages[max(at - 1, 0)]
        case (.char("G"), false), (.end, _): settings = pages.last
        case (.home, _): settings = pages.first
        case (.char("l"), false), (.right, _), (.enter, _): settingsInPage = true
        case (.char("d"), true), (.pageDown, _), (.char("u"), true), (.pageUp, _):
            _ = settingsRows.press(key)
        case (.char("q"), false): settings = nil
        default: break
        }
    }

    /// Looks at what changes without the app when a page that shows it is seen,
    /// and again and again while it is the one with the hub and the devices.
    func watchSettings(_ page: SettingsPage) async {
        guard windowShown, page == .devices || page == .permissions || page == .general
        else { return }
        if page == .devices {
            localConnection?.forgetAwake()
            await localConnection?.refreshAwake()
        }
        await refreshNotificationPermission()
        var rounds = 0
        repeat {
            await localHub.poll()
            if page == .devices {
                await localHub.loadReach()
                await localConnection?.refreshAwake()
                // The guide waits for a phone that comes from elsewhere.
                if rounds % (settingsDetail == .reach ? 2 : 10) == 0 { await refreshDevices() }
            }
            rounds += 1
            try? await Task.sleep(for: .seconds(3))
        } while page == .devices && !Task.isCancelled
    }

    func closeSetUp() {
        agents.closeSetUp(on: agents.setUp.flatMap { machine(id: $0.machine) })
        desk.placeKeyboard()
    }
}

/// Automatic, Light and Dark as tiles: letters on the ground of each.
struct ThemeTiles: View {
    @Binding var choice: ThemeChoice

    var body: some View {
        HStack(spacing: Space.x8) {
            ForEach(ThemeChoice.allCases) { item in
                ThemeTile(item: item, selected: choice == item) { choice = item }
            }
        }
    }
}

private struct ThemeTile: View {
    @Environment(\.appLanguage) private var lang
    let item: ThemeChoice
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.field)
        Button(action: action) {
            VStack(spacing: Space.x6) {
                ZStack {
                    ground
                    Text("Aa")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(letters)
                }
                .frame(height: Size.themeTile)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        selected ? theme.accent : theme.line,
                        lineWidth: selected ? 2 : Size.cardLine))
                Text(item.label(in: lang))
                    .text(.body, selected ? .medium : .regular)
                    .foregroundStyle(selected ? theme.ink : theme.secondary)
            }
            .frame(maxWidth: .infinity)
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .focusable(false)
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(item.label(in: lang))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var letters: Color {
        switch item {
        case .system: theme.accent
        case .light: Theme.light.ink
        case .dark: Theme.dark.ink
        }
    }

    /// Automatic is light, and dark beyond a slanted edge.
    @ViewBuilder private var ground: some View {
        switch item {
        case .light: Theme.light.background
        case .dark: Theme.dark.background
        case .system:
            Theme.light.background.overlay {
                GeometryReader { area in
                    let (width, height) = (area.size.width, area.size.height)
                    Path { path in
                        path.move(to: CGPoint(x: width / 2 + height * 0.23, y: 0))
                        path.addLine(to: CGPoint(x: width, y: 0))
                        path.addLine(to: CGPoint(x: width, y: height))
                        path.addLine(to: CGPoint(x: width / 2 - height * 0.23, y: height))
                    }
                    .fill(Theme.dark.background)
                }
            }
        }
    }
}
