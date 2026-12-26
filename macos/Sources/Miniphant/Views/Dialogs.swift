import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI

/// Gives a machine a name of the user's own.
struct RenameSheet: View {
    let model: AppModel
    let machine: HubSession

    @Environment(\.appLanguage) private var lang
    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        SheetFrame(
            title: lang.t("Rename machine", "マシンの名前を変更"),
            message: lang.t(
                "The name is only used in this app. Leave it empty to use the hub's name.",
                "この名前はこのアプリでのみ使います。空にするとハブの名前を使います。"),
            width: Size.dialog
        ) {
            Field(label: lang.t("Name", "名前")) {
                TextBox(label: lang.t("Name", "名前"), text: $name)
                    .focused($focused)
            }
        } actions: {
            Button(lang.t("Cancel", "キャンセル")) { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(lang.t("Rename", "名前を変更")) {
                model.rename(machine, to: name)
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
        }
        .onAppear {
            name = machine.customName ?? ""
            focused = true
        }
    }
}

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
                found = try await machine.check()
            } catch {
                failure = connectProblem(error, name: model.host(of: machine) ?? machine.name)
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
        case .unreached(let hints, let onlyDirect, let detail):
            let advice = CheckAdvice.advice(
                hints: hints.map(CheckAdvice.init), onlyDirect: onlyDirect,
                localNetworkAllowed: nil)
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
                "That Miniphant may reach the local network: System Settings › Privacy & Security › Local Network. Nothing else leads to the machine now.",
                "ローカルネットワークへのアクセスが許可されていること（「システム設定」›「プライバシーとセキュリティ」›「ローカルネットワーク」）。現在はほかに接続方法がありません。"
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
        case .noRelay:
            lang.t(
                "That this Mac is on the same network. “\(name)” uses no relay, so only a direct way leads to it.",
                "このMacが同じネットワークにあること。「\(name)」は中継を使わないため、直接の接続しかできません。")
        case .offline:
            lang.t("That this Mac is online.", "このMacがインターネットに接続していること。")
        case .relayReachable:
            lang.t(
                "That your relay is up and this network leads to it.",
                "自分の中継が動作していて、このネットワークから接続できること。")
        case .notAdmitted:
            lang.t(
                "That “\(name)” has the token your relay takes now.",
                "「\(name)」に設定したトークンが、中継の現在のトークンと同じであること。")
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
            case .noRelay: .noRelay
            case .offline: .offline
            case .relayReachable: .relayReachable
            case .notAdmitted: .notAdmitted
            }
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
