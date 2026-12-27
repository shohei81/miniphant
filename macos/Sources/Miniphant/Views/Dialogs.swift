import ConnectionRules
import DeviceRules
import HubSession
import MphantFFI
import SwiftUI

/// Connects to a machine once from the network this Mac is on now and says
/// whether that reached it, in which way and with what access, or what to
/// check.
struct CheckSheet: View {
    let model: AppModel
    let machine: HubSession

    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss
    @ViewState private var round = 0
    @ViewState private var found: ConnectionCheck?
    /// Whether macOS lets the app through to the machine.
    @ViewState private var access = LocalNetworkAccess.free
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(
            title: lang.t("Connection to “\(machine.name)”", "「\(machine.name)」への接続"),
            width: Size.sheet
        ) {
            VStack(alignment: .leading, spacing: Space.x12) {
                if let failure {
                    ErrorLine(message: failure)
                } else if let found {
                    result(found)
                } else {
                    HStack(spacing: Space.x8) {
                        Spinner()
                        DetailText(
                            lang.t(
                                "Connecting from the network this Mac is on now…",
                                "このMacの現在のネットワークから接続しています…"))
                    }
                }
            }
        } actions: {
            Button(lang.t("Check again", "もう一度確認")) { round += 1 }
                .buttonStyle(.pill)
                .disabled(found == nil && failure == nil)
            Button(lang.t("Done", "完了")) { dismiss() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        }
        .task(id: round) {
            found = nil
            failure = nil
            do {
                let check = try await machine.check()
                if case .unreached = check { access = await model.access(to: machine) }
                found = check
            } catch {
                let kept = isUnreached(error) ? await model.access(to: machine) : .free
                failure =
                    kept.sentence(japanese: lang == .ja)
                    ?? connectProblem(error, name: model.host(of: machine) ?? machine.name)
            }
        }
    }

    @ViewBuilder
    private func result(_ check: ConnectionCheck) -> some View {
        switch check {
        case .reached(let route, let control):
            Text(
                lang.t(
                    "Reached “\(machine.name)”: the machine you added, by the certificate it showed.",
                    "「\(machine.name)」に接続できました。証明書から、追加したマシンと同じであることを確認しました。")
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
            Field(label: lang.t("How it is reached", "接続方法")) {
                Text(
                    [route.name(in: lang), model.host(of: machine)].compactMap { $0 }
                        .joined(separator: " · ")
                )
                .text(.body)
            }
            Field(label: lang.t("Access", "アクセス")) {
                Text(
                    control
                        ? lang.t(
                            "Control: this Mac can type into sessions and start them.",
                            "操作可能: このMacからセッションの起動と入力ができます。")
                        : lang.t(
                            "Read-only: this Mac can watch and read, not type.",
                            "読み取り専用: このMacは表示のみで、入力はできません。")
                )
                .text(.body)
            }
        case .unreached(let hints, let detail):
            let advice = CheckAdvice.advice(
                hints: hints.map(CheckAdvice.init), localNetworkAllowed: access == .free)
            if let said = advice.first, said.isFinal {
                ErrorLine(message: text(of: said))
            } else {
                Text(
                    lang.t(
                        "Could not reach “\(machine.name)”. Check:",
                        "「\(machine.name)」に接続できませんでした。次を確認してください:")
                )
                .text(.body)
                ForEach(Array(advice.enumerated()), id: \.offset) { _, item in
                    Text("• \(text(of: item))")
                        .text(.body)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Well(text: detail, maxLines: 4, wraps: true)
        }
    }

    private func text(of advice: CheckAdvice) -> String {
        let name = machine.name
        return switch advice {
        case .localNetwork:
            lang.t(
                "That Miniphant may reach the local network: System Settings › Privacy & Security › Local Network.",
                "ローカルネットワークへのアクセスが許可されていること（「システム設定」›「プライバシーとセキュリティ」›「ローカルネットワーク」）。"
            )
        case .revoked:
            lang.t(
                "“\(name)” no longer admits this Mac: it was removed there in Settings › Devices.",
                "「\(name)」の「設定」›「デバイス」からこのMacが削除されています。")
        case .outdated:
            lang.t(
                "Miniphant on “\(name)” is too old for this app. Update it there.",
                "「\(name)」のMiniphantが古いため接続できません。接続先で更新してください。")
        case .otherHub:
            lang.t(
                "What answers there. It is not the machine you added, and nothing was sent to it.",
                "応答している相手。追加したマシンではないため、何も送信していません。")
        case .hubAwake:
            lang.t(
                "That “\(name)” is awake and Miniphant is running there.",
                "「\(name)」がスリープしておらず、Miniphantが動作していること。")
        case .tailscaleOn:
            lang.t(
                "Away from its network, that Tailscale is on there and here.",
                "別のネットワークからは、両方でTailscaleがオンになっていること。")
        case .sameNetwork:
            lang.t(
                "That this Mac is on the same network. To reach “\(name)” from anywhere, turn Tailscale on there and here, then connect once on that network.",
                "このMacが同じネットワークにあること。「\(name)」にどこからでもつなぐには、両方でTailscaleをオンにし、同じネットワークで一度つないでください。"
            )
        }
    }
}

extension CheckAdvice {
    init(_ hint: CheckHint) {
        self =
            switch hint {
            case .revoked: .revoked
            case .outdated: .outdated
            case .otherHub: .otherHub
            case .hubAwake: .hubAwake
            case .tailscaleOn: .tailscaleOn
            case .sameNetwork: .sameNetwork
            }
    }
}

/// Asks before something ends on all of the user's devices. With a device that
/// goes, those it let in have a switch each, to keep them, and the machine it
/// runs on has one to go as well.
struct EndingSheet: View {
    let model: AppModel
    let ending: AppModel.Ending

    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss
    /// The devices that go with it.
    @ViewState private var going: Set<String> = []
    @ViewState private var itsMachine = true

    var body: some View {
        let asks = ending.asks
        SheetFrame(
            title: asks.title, message: asks.text,
            width: asks.letIn.isEmpty ? Size.dialog : Size.sheet
        ) {
            if !asks.letIn.isEmpty {
                VStack(alignment: .leading, spacing: Space.x8) {
                    Text(asks.letInTitle)
                        .text(.body)
                        .fixedSize(horizontal: false, vertical: true)
                    SettingsGroup {
                        ForEach(asks.letIn, id: \.id) { device in
                            GroupRow(
                                icon: device.icon, label: device.name,
                                detail: device.since.map(added)
                            ) {
                                Switch(label: device.name, isOn: keeps(device.id))
                            }
                        }
                    }
                }
            }
            if let title = asks.itsMachine {
                SettingsGroup {
                    GroupRow(icon: Glyph.server.rawValue, label: title) {
                        Switch(label: title, isOn: $itsMachine)
                    }
                }
            }
        } actions: {
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(asks.button) {
                dismiss()
                model.carryOut(
                    ending.act, keep: asks.letIn.map(\.id).filter { !going.contains($0) },
                    itsMachine: asks.itsMachine != nil && itsMachine)
            }
            .buttonStyle(.pill(.danger))
            .keyboardShortcut(.defaultAction)
        }
    }

    private func keeps(_ id: String) -> Binding<Bool> {
        Binding {
            !going.contains(id)
        } set: { stays in
            if stays { going.remove(id) } else { going.insert(id) }
        }
    }

    private func added(_ since: UInt64) -> String {
        agoText(
            Date(timeIntervalSince1970: TimeInterval(since)), now: Date(), japanese: lang == .ja)
    }
}

/// What a hub answered to an action that has no form to show it in: the
/// hub's own words, which say what to change.
struct FailureSheet: View {
    let failure: AppModel.Failure
    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetFrame(title: lang.t("The hub did not do that", "ハブが操作を実行できませんでした"), width: Size.dialog)
        {
            ErrorLine(message: failure.message)
        } actions: {
            Button(lang.t("OK", "OK")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.defaultAction)
        }
        .onExitCommand { dismiss() }
    }
}
