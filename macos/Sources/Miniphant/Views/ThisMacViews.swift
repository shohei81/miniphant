import AppKit
import DeviceRules
import HubSession
import MphantFFI
import SwiftUI

/// The page of the first start, in place of the windows: nothing on it has to
/// be done, and all of it counts at once.
struct WelcomeView: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    private static let width: CGFloat = 640

    var body: some View {
        let ready = model.machines.contains { $0.state == .connected && $0.control }
        // Under the settings nobody looks at it.
        let seen = model.windowShown && model.settings == nil
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.x12) {
                    Icon(.miniphant, size: 32)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(lang.t("Welcome to Miniphant", "Miniphantへようこそ"))
                            .text(.title, .semibold)
                            .accessibilityAddTraits(.isHeader)
                        DetailText(
                            lang.t(
                                "Set up what you like now, the rest at any time in Settings.",
                                "必要なものだけ設定してください。残りはいつでも「設定」で変更できます。"))
                    }
                }
                .padding(.top, Space.x24)
                .padding(.bottom, Space.x4)
                RowPageView(
                    page: model.welcomeRows,
                    active: model.settings == nil && model.desk.shown.picker == nil
                        && !model.desk.shown.sidebar.focused)
            }
            .frame(maxWidth: Self.width)
            .padding(.horizontal, Space.x24)
            Line()
            HStack {
                DetailText(
                    ready
                        ? ""
                        : lang.t(
                            "Run agents on this Mac, or add a machine, to start.",
                            "このMacでエージェントを動かすか、マシンを追加すると始められます。"))
                Spacer()
                Button {
                    model.desk.run("agent.new")
                } label: {
                    HStack(spacing: Space.x8) {
                        Text(lang.t("Start", "はじめる"))
                        if let keys = model.desk.keys(of: "agent.new") { KeyText(keys: keys) }
                    }
                }
                .buttonStyle(.pill(ready ? .primary : .normal))
                .focusable(false)
                .disabled(!ready)
            }
            .frame(maxWidth: Self.width)
            .frame(height: 56)
            .padding(.horizontal, Space.x24)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .task(id: seen) { if seen { await watch() } }
        .task { model.desk.findImports() }
        // A second Return would ask to stop what the first one started.
        .onChange(of: model.localConnection?.state == .connected) { _, runs in
            if runs { model.welcomeRows.pass("hub") }
        }
        .onReceive(
            NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in
            Task { await model.refreshNotificationPermission() }
        }
    }

    private func watch() async {
        await model.refreshNotificationPermission()
        while !Task.isCancelled {
            await model.localHub.poll()
            try? await Task.sleep(for: .seconds(2))
        }
    }
}

/// The vendor's own command that signs in to an agent or installs it, in its
/// terminal over whatever asked for it.
struct SetUpView: View {
    let model: AppModel
    let setUp: Agents.SetUp
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        let title =
            setUp.step == .install
            ? lang.t("Install \(setUp.title)", "\(setUp.title)をインストール")
            : lang.t("Sign in to \(setUp.title)", "\(setUp.title)にサインイン")
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.x6) {
                AgentMark(icon: agentIcon(harness: setUp.harness) ?? "", size: Size.smallIcon)
                Text(title).font(TextStyle.detail.font(.semibold))
                Spacer()
                Button {
                    model.closeSetUp()
                } label: {
                    KeyLabel(keys: "⌃W C")
                }
                .buttonStyle(.plain)
                .focusable(false)
                .accessibilityLabel(lang.t("Close", "閉じる"))
            }
            .foregroundStyle(theme.secondary)
            .frame(height: Size.row)
            Group {
                if let problem = setUp.problem ?? setUp.terminal?.problem {
                    ErrorLine(message: problem)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                } else if let terminal = setUp.terminal {
                    TerminalView(terminal: terminal, part: .rows(from: 0), room: Agents.room)
                } else {
                    LoadingLine(text: lang.t("Starting", "起動中"))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(width: Agents.room.width, height: Agents.room.height)
            .padding(.bottom, Space.x12)
        }
        .padding(.horizontal, Space.x12)
        .fixedSize()
        .panel(floats: true, ground: theme.background)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
        .accessibilityAddTraits(.isModal)
    }
}

/// Gives a device another name, here and on every machine it may use.
struct RenameSheet: View {
    let model: AppModel
    let what: AppModel.Renaming

    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        let problem = problem
        SheetFrame(
            title: lang.t("Rename “\(before)”", "「\(before)」の名前を変更"),
            message: message, width: Size.dialog
        ) {
            Field(label: lang.t("Name", "名前")) {
                TextBox(label: lang.t("Name", "名前"), text: $name)
                    .focused($focused)
            }
            if let problem, newName != before, !newName.isEmpty {
                ErrorLine(message: problem)
            }
        } actions: {
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(lang.t("Rename", "名前を変更")) {
                switch what {
                case .device(let device): model.rename(device, to: newName)
                case .machine(let machine): model.rename(machine, to: newName)
                }
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(problem != nil || newName == before)
        }
        .onAppear {
            name = before
            focused = true
        }
    }

    private var before: String {
        switch what {
        case .device(let device): device.name
        case .machine(let machine): machine.name
        }
    }

    /// Whether it has a name of its own to go back to, without one of the user's.
    private var isMachine: Bool {
        switch what {
        case .device(let device): device.machine != nil
        case .machine: true
        }
    }

    private var message: String {
        isMachine
            ? lang.t(
                "The device stays connected. Leave the name empty to use its own.",
                "接続はそのままです。空にすると本来の名前を使います。")
            : lang.t(
                "The device stays connected; only what your machines call it changes.",
                "接続はそのままで、マシンでの名前だけが変わります。")
    }

    private var newName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var problem: String? {
        if newName.isEmpty, isMachine { return nil }
        guard case .device(let device) = what else { return nil }
        // The names of the others on the same machines.
        let machines = Set(device.uses.map(\.machine.id))
        let taken = Set(
            model.devices.filter { $0.id != device.id }.flatMap(\.uses)
                .filter { machines.contains($0.machine.id) }.map(\.name))
        return deviceNameProblem(newName, taken: taken, japanese: lang == .ja)
    }
}

/// Stops running agents on this Mac: takes its hub off again. Its sessions run
/// in a process of their own and would go on without it, so the sheet says how
/// many there are.
struct UninstallSheet: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let running = model.localConnection?.sessions.count ?? 0
        SheetFrame(
            title: lang.t(
                "Stop running agents on this Mac?", "このMacでエージェントを動かすのをやめますか？"),
            message: lang.t(
                "The hub is taken off this Mac, with the mph and mphd commands if you installed them. What is in \(model.localHub.homeName) stays, so turning it on again brings your devices back.",
                "ハブをこのMacから削除します。インストールしたmphとmphdコマンドも削除されます。\(model.localHub.homeName) の内容は残るため、オンに戻せば登録済みのデバイスも使えます。"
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
            let stop = SheetAnswers.Answer(
                title: running > 0
                    ? lang.t("End sessions", "終了して停止") : lang.t("Stop", "停止"), kind: .danger
            ) {
                uninstall(ending: running > 0)
            }
            let leave = SheetAnswers.Answer(title: lang.t("Leave running", "実行したまま")) {
                uninstall(ending: false)
            }
            SheetAnswers(answers: running > 0 ? [leave, stop] : [stop])
                // One ends meanwhile: there are other answers then.
                .id(running > 0)
        }
    }

    private func uninstall(ending: Bool) {
        dismiss()
        model.uninstallHub(endingSessions: ending)
    }
}
