import AppKit
import DeviceRules
import HubSession
import MphantFFI
import SwiftUI

// MARK: - First run

/// What an empty window shows while there is no machine: the offer to run a hub
/// on this Mac, said in one sentence.
struct FirstRunView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let hub = model.localHub
        VStack(spacing: Space.x16) {
            VStack(spacing: Space.x4) {
                Text(title)
                    .text(.header, .semibold)
                    .accessibilityAddTraits(.isHeader)
                Text(sentence)
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Space.x8) {
                Button(lang.t("Add another machine", "別のマシンを追加")) { model.desk.run("machine.add") }
                    .buttonStyle(.pill)
                Button(action) { model.setUpThisMac() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(hub.busy)
            }
            // A line's room is kept, so what is said in it moves nothing.
            Group {
                if hub.busy {
                    LoadingLine(text: lang.t("Starting the hub", "ハブを起動中"))
                } else if let failure = hub.failure {
                    ErrorLine(message: failure)
                        .multilineTextAlignment(.center)
                }
            }
            .frame(minHeight: TextStyle.body.lineHeight)
        }
        .frame(maxWidth: Size.sheet)
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task { await hub.poll() }
    }

    private var title: String {
        switch model.localHub.state {
        case .absent: lang.t("Run Miniphant on this Mac", "このMacでMiniphantを実行")
        case .foreign: lang.t("A hub runs on this Mac", "このMacでハブが動作しています")
        case .stopped, .starting, .running:
            lang.t("A hub is set up on this Mac", "このMacにはハブが設定されています")
        }
    }

    private var sentence: String {
        switch model.localHub.state {
        case .absent:
            lang.t(
                "Your sessions live in a hub: a small program that keeps running in the background on this Mac and starts when you log in.",
                "セッションはハブで管理されます。ハブはログイン時に起動し、このMacのバックグラウンドで動作します。")
        case .foreign:
            lang.t(
                "It was started outside Miniphant. The app connects to it and leaves it as it is.",
                "Miniphantの外で起動されています。アプリは設定を変更せずに接続します。")
        case .stopped, .starting, .running:
            lang.t(
                "The app connects to it, and starts it if it is stopped.",
                "アプリがハブに接続し、停止中なら起動します。")
        }
    }

    private var action: String {
        model.localHub.state == .absent
            ? lang.t("Run the hub", "ハブを起動") : lang.t("Connect", "接続")
    }
}

// MARK: - Settings › Machines

/// This Mac: whether others nearby find it, whether its hub runs and starts at
/// login, and the way to take that off again.
struct ThisMacSection: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel

    var body: some View {
        let hub = model.localHub
        VStack(alignment: .leading, spacing: Space.x8) {
            SettingsSection(label: lang.t("This Mac", "このMac")) {
                if model.localConnection != nil {
                    SettingsRow(
                        icon: .radio, label: lang.t("Visible nearby", "近くのパソコンに表示"),
                        detail: lang.t(
                            "Computers on the same network find it while Miniphant is open, and may ask to connect",
                            "Miniphantを開いているあいだ、同じネットワークのパソコンから見つけて接続を求められます")
                    ) {
                        Switch(
                            label: lang.t("Visible nearby", "近くのパソコンに表示"),
                            isOn: $model.visibleNearby)
                    }
                }
                switch hub.state {
                case .absent:
                    SettingsRow(
                        icon: .server,
                        label: lang.t("Hub", "ハブ"),
                        detail: lang.t(
                            "Not set up. It keeps your sessions, in the background",
                            "未設定です。バックグラウンドでセッションを管理します")
                    ) {
                        HubButton(title: lang.t("Set up", "設定する"), hub: hub) {
                            model.setUpThisMac()
                        }
                    }
                case .foreign:
                    SettingsRow(
                        icon: .server,
                        label: lang.t("Hub", "ハブ"),
                        detail: lang.t(
                            "Running, started outside Miniphant", "実行中（Miniphantの外で起動）")
                    ) {
                        if model.localConnection == nil {
                            HubButton(title: lang.t("Connect", "接続"), hub: hub) {
                                model.setUpThisMac()
                            }
                        }
                    }
                case .stopped, .starting, .running:
                    SettingsRow(icon: .server, label: lang.t("Hub", "ハブ"), detail: status) {
                        if hub.state == .stopped {
                            HubButton(title: lang.t("Start", "起動"), hub: hub) { model.startHub() }
                        } else {
                            HubButton(title: lang.t("Stop", "停止"), hub: hub) { model.stopHub() }
                        }
                    }
                    SettingsRow(
                        icon: .power,
                        label: lang.t("Start at login", "ログイン時に起動"),
                        detail: lang.t(
                            "Other devices then reach this Mac's sessions without the app",
                            "アプリを開かなくても、ほかのデバイスからこのMacのセッションに接続できます")
                    ) {
                        Switch(
                            label: lang.t("Start at login", "ログイン時に起動"),
                            isOn: Binding(
                                get: { hub.startsAtLogin },
                                set: { model.setHubStartsAtLogin($0) }))
                    }
                    SettingsRow(
                        icon: .trash,
                        label: lang.t("Uninstall hub", "ハブをアンインストール"),
                        detail: lang.t(
                            "What is in \(hub.homeName) stays",
                            "\(hub.homeName) の内容は残ります")
                    ) {
                        Button(lang.t("Uninstall", "アンインストール")) { model.uninstallingHub = true }
                            .buttonStyle(.pill)
                    }
                }
                SettingsRow(
                    icon: .squareTerminal, label: lang.t("Command line", "コマンドライン"),
                    detail: commandLineDetail
                ) {
                    if hub.commandLine == nil {
                        Button(lang.t("Install", "インストール")) { model.installCommandLine() }
                            .buttonStyle(.pill)
                    } else {
                        Button(lang.t("Remove", "削除")) { model.removeCommandLine() }
                            .buttonStyle(.pill)
                    }
                }
            }
            .disabled(hub.busy)
            if let failure = hub.failure {
                ErrorLine(message: failure)
                    .padding(.horizontal, Space.x4)
            }
        }
        // What launchd and the network say changes without the app.
        .task {
            while !Task.isCancelled {
                await hub.poll()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private var status: String {
        let hub = model.localHub
        switch hub.state {
        case .running: return lang.t("Running", "実行中")
        case .stopped: return lang.t("Stopped", "停止中")
        case .starting:
            return hub.busy
                ? lang.t("Starting", "起動中")
                : lang.t(
                    "Started, and not answering. Its log is \(hub.logName)",
                    "起動しましたが応答がありません。ログは \(hub.logName) にあります")
        case .absent, .foreign: return ""
        }
    }

    private var commandLineDetail: String {
        let hub = model.localHub
        guard let directory = hub.commandLineName else {
            return lang.t("mph and mphd, for the terminal", "ターミナル用のmphとmphd")
        }
        return hub.commandLineOnPath
            ? lang.t("mph and mphd are in \(directory)", "mphとmphdは\(directory)にあります")
            : lang.t(
                "mph and mphd are in \(directory), which your shell does not search yet",
                "mphとmphdは\(directory)にあります。シェルの検索パスに追加してください")
    }
}

/// The button of the hub's row, with the spinner of what it started in a
/// slot of its own beside it.
private struct HubButton: View {
    let title: String
    let hub: LocalHub
    let action: () -> Void

    var body: some View {
        HStack(spacing: Space.x8) {
            Spinner()
                .opacity(hub.busy ? 1 : 0)
                .accessibilityHidden(!hub.busy)
            Button(title, action: action)
                .buttonStyle(.pill)
        }
    }
}

/// Whether a newer version has been released, and whether the app asks.
struct UpdatesSection: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var updates: Updates

    var body: some View {
        SettingsSection(label: lang.t("Updates", "アップデート")) {
            SettingsRow(icon: .download, label: "Miniphant \(updates.version)", detail: status) {
                HStack(spacing: Space.x8) {
                    Spinner()
                        .opacity(updates.state == .checking ? 1 : 0)
                        .accessibilityHidden(updates.state != .checking)
                    if case .available = updates.state {
                        Button(lang.t("Download", "ダウンロード")) { updates.open() }
                            .buttonStyle(.pill)
                    } else {
                        Button(lang.t("Check now", "今すぐ確認")) {
                            Task { await updates.check() }
                        }
                        .buttonStyle(.pill)
                        .disabled(updates.state == .checking)
                    }
                }
            }
            SettingsRow(
                icon: .clock,
                label: lang.t("Check automatically", "自動で確認"),
                detail: lang.t(
                    "Asks GitHub for the newest release once a day",
                    "最新リリースを毎日GitHubで確認します")
            ) {
                Switch(label: lang.t("Check automatically", "自動で確認"), isOn: $updates.automatic)
            }
        }
    }

    private var status: String {
        switch updates.state {
        case .unknown: lang.t("Not checked yet", "未確認")
        case .checking: lang.t("Asking GitHub", "GitHubに問い合わせ中")
        case .current: lang.t("This is the newest version", "最新バージョンです")
        case .available(let version, _):
            lang.t(
                "Version \(version) is out, on its page at GitHub",
                "GitHubでバージョン\(version)が公開されました")
        case .failed: lang.t("GitHub could not be asked", "GitHubに接続できませんでした")
        }
    }
}

// MARK: - Settings › Devices

/// Gives a device another name on every machine it may reach. It stays
/// connected; the name is what the machines and the list call it.
struct RenameDeviceSheet: View {
    let model: AppModel
    let device: PairedDevice

    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        let problem = deviceNameProblem(newName, taken: taken, japanese: lang == .ja)
        SheetFrame(
            title: lang.t("Rename “\(device.name)”", "「\(device.name)」の名前を変更"),
            message:
                lang.t(
                    "The device stays connected; only what your machines call it changes.",
                    "接続はそのままで、マシンでの名前だけが変わります。"),
            width: Size.dialog
        ) {
            Field(label: lang.t("Name", "名前")) {
                TextBox(label: lang.t("Name", "名前"), text: $name)
                    .focused($focused)
            }
            if let problem, newName != device.name, !newName.isEmpty {
                ErrorLine(message: problem)
            }
        } actions: {
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(lang.t("Rename", "名前を変更")) {
                model.rename(device, to: newName)
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(problem != nil || newName == device.name)
        }
        .onAppear {
            name = device.name
            focused = true
        }
    }

    private var newName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The names of the other devices.
    private var taken: Set<String> {
        let machines = Set(device.machines)
        return Set(
            model.pairedDevices
                .filter { $0.id != device.id && !machines.isDisjoint(with: $0.machines) }
                .map(\.name))
    }
}

/// Takes the hub off this Mac. Its sessions run in a process of their own and
/// would go on without it, so the sheet says how many there are.
struct UninstallSheet: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let running = model.localConnection?.sessions.count ?? 0
        SheetFrame(
            title: lang.t("Uninstall the hub?", "ハブをアンインストールしますか？"),
            message: lang.t(
                "The hub is stopped and taken off this Mac, with the mph and mphd commands if you installed them. What is in \(model.localHub.homeName) stays.",
                "ハブを停止してこのMacから削除します。インストールしたmphとmphdコマンドも削除されます。\(model.localHub.homeName) の内容は残ります。"
            ), width: Size.dialog
        ) {
            if running > 0 {
                Text(
                    running == 1
                        ? lang.t(
                            "1 session runs. Unless you end it, it goes on without the hub, out of reach until a hub is set up again.",
                            "1個のセッションが実行中です。終了しない場合、ハブを再設定するまで操作できないまま動き続けます。")
                        : lang.t(
                            "\(running) sessions run. Unless you end them, they go on without the hub, out of reach until a hub is set up again.",
                            "\(running)個のセッションが実行中です。終了しない場合、ハブを再設定するまで操作できないまま動き続けます。")
                )
                .text(.body)
                .fixedSize(horizontal: false, vertical: true)
            }
        } actions: {
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            if running > 0 {
                Button(lang.t("Leave running", "実行したまま")) { uninstall(ending: false) }
                    .buttonStyle(.pill)
            }
            Button(
                running > 0
                    ? lang.t("End sessions", "終了して削除")
                    : lang.t("Uninstall", "アンインストール")
            ) {
                uninstall(ending: running > 0)
            }
            .buttonStyle(.pill(.danger))
            .keyboardShortcut(.defaultAction)
        }
    }

    private func uninstall(ending: Bool) {
        dismiss()
        model.uninstallHub(endingSessions: ending)
    }
}
