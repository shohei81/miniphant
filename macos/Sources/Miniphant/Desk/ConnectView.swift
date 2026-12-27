import ConnectionRules
import MphantFFI
import SwiftUI

/// What stands in the picker *Add a machine* once a machine was picked and
/// something is asked: the digits, a terminal, or why it did not work.
struct ConnectView: View {
    let connect: DeskConnect
    let answer: (DeskConnectAnswer) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        switch connect.state {
        case .connecting:
            EmptyView()
        case .digits(let number, let allowed, let both, let own, let confirmed):
            digits(number, allowed: allowed, both: both, own: own, confirmed: confirmed)
        case .needsTerminal(let line):
            answers(
                icon: .squareTerminal,
                title: lang.t(
                    "\(connect.name) wants you to sign in", "\(connect.name)へのサインインが必要です"),
                text: lang.t(
                    "Its password or a new host key has to be answered in a terminal. Miniphant goes on by itself afterwards.",
                    "パスワードやホスト鍵の確認は、ターミナルで行います。終わると自動で接続を続けます。"),
                line: line, yes: lang.t("Open a terminal", "ターミナルを開く"))
        case .notInstalled(let line):
            answers(
                icon: .download,
                title: lang.t(
                    "There is no Miniphant on \(connect.name)", "\(connect.name)にMiniphantがありません"),
                text: lang.t(
                    "Install it there? This line runs in a terminal, where you can watch it.",
                    "インストールしますか？次のコマンドをターミナルで実行します。"),
                line: line, yes: lang.t("Install", "インストール"))
        case .networkAsked:
            asked
        case .networkDenied:
            failed(
                LocalNetworkAccess.denied.sentence(japanese: lang == .ja) ?? "",
                remedy: lang.t("Open System Settings", "システム設定を開く"))
        case .failed(let problem):
            failed(problem, remedy: lang.t("Try again", "もう一度試す"))
        }
    }

    /// macOS has a question on the screen, and nothing goes on before it is
    /// answered.
    private var asked: some View {
        VStack(alignment: .leading, spacing: Space.x14) {
            HStack(alignment: .top, spacing: Space.x8) {
                Icon(.radio, size: Size.largeIcon)
                    .foregroundStyle(theme.secondary)
                    .frame(height: TextStyle.chat.lineHeight)
                Text(LocalNetworkAccess.asked.sentence(japanese: lang == .ja) ?? "")
                    .text(.chat)
                    .fixedSize(horizontal: false, vertical: true)
            }
            waiting(lang.t("Waiting for your answer", "回答を待っています"))
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x8)
        .padding(.bottom, Space.x14)
    }

    /// What is waited for, and the way out.
    private func waiting(_ text: String) -> some View {
        HStack(spacing: Space.x8) {
            Spinner()
            Text(text)
            Spacer(minLength: 0)
            Button {
                answer(.stop)
            } label: {
                HStack(spacing: Space.x6) {
                    KeyLabel(keys: "esc")
                    Text(lang.t("Stop", "中止"))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .font(TextStyle.detail.font())
        .foregroundStyle(theme.secondary)
        .frame(height: Space.x20)
    }

    private func digits(
        _ number: String, allowed: Bool, both: Bool, own: Bool, confirmed: Bool
    ) -> some View {
        VStack(spacing: Space.x12) {
            Badge(icon: connect.icon)
            Text(
                allowed
                    ? lang.t(
                        "\(connect.name) allowed it. Does it show \(number)?",
                        "\(connect.name)が許可しました。相手の画面にも\(number)と出ていますか？")
                    : lang.t(
                        "\(connect.name) shows the same number",
                        "\(connect.name)にも同じ数字が出ています")
            )
            .text(.name, .semibold)
            .fixedSize(horizontal: false, vertical: true)
            .multilineTextAlignment(.center)
            Digits(number: number)
            if allowed {
                if own {
                    wish(
                        lang.t(
                            "\(connect.name) says that this computer is its user's own.",
                            "\(connect.name)では、このパソコンも自分のデバイスとされています。"))
                    ownButtons(busy: confirmed)
                        .padding(.top, Space.x8)
                } else {
                    if both {
                        wish(
                            lang.t(
                                "\(connect.name) also wants to type in the sessions of this computer.",
                                "\(connect.name)は、このパソコンのセッションの操作も求めています。"))
                    }
                    buttons(
                        no: lang.t("Stop", "中止"), yes: lang.t("Connect", "接続"), both: both,
                        busy: confirmed
                    )
                    .padding(.top, Space.x8)
                }
            } else {
                Text(
                    lang.t(
                        "If it does, choose Allow there. If not, stop here.",
                        "同じなら、相手の画面で許可してください。違うときは中止してください。")
                )
                .text(.name)
                .foregroundStyle(theme.secondary)
                waiting(lang.t("Waiting for its answer", "相手の返事を待っています"))
                    .padding(.top, Space.x8)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x16)
        .padding(.bottom, Space.x14)
    }

    /// What the other side has said it wants.
    private func wish(_ text: String) -> some View {
        Text(text)
            .text(.name)
            .foregroundStyle(theme.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// Whether the other machine is the user's own. What the buttons say needs
    /// a line each.
    private func ownButtons(busy: Bool) -> some View {
        VStack(spacing: Space.x8) {
            Button {
                answer(.go)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(lang.t("It is mine: same digits", "自分のデバイスです（同じ数字）"))
                    if busy { Spinner() } else { KeyText(keys: "⏎") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill(.primary))
            .disabled(busy)
            Button {
                answer(.goOneWay)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(
                        lang.t("Only open its sessions: same digits", "セッションを開くだけ（同じ数字）"))
                    KeyLabel(keys: "o")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
            .disabled(busy)
            Button {
                answer(.stop)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(lang.t("Stop", "中止"))
                    KeyLabel(keys: "esc")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
        }
    }

    /// `both`: letting the other machine in here, too, can be chosen.
    private func buttons(no: String, yes: String, both: Bool = false, busy: Bool) -> some View {
        HStack(spacing: Space.x8) {
            Button {
                answer(.stop)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(no)
                    KeyLabel(keys: "esc")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
            if both {
                Button {
                    answer(.goBothWays)
                } label: {
                    HStack(spacing: Space.x8) {
                        Text(lang.t("Connect both ways", "双方向で接続"))
                        KeyLabel(keys: "b")
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.pill)
                .disabled(busy)
            }
            Button {
                answer(.go)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(yes)
                    if busy { Spinner() } else { KeyText(keys: "⏎") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill(.primary))
            .disabled(busy)
        }
    }

    private func answers(
        icon: Glyph, title: String, text: String, line: String, yes: String
    ) -> some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            HStack(alignment: .top, spacing: Space.x8) {
                Icon(icon, size: Size.largeIcon)
                    .foregroundStyle(theme.secondary)
                    .frame(height: TextStyle.name.lineHeight)
                Text(title)
                    .text(.name, .semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
            Text(text)
                .text(.chat)
                .fixedSize(horizontal: false, vertical: true)
            Text(line)
                .mono()
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
            VStack(spacing: 0) {
                ChoiceRow(
                    number: 1,
                    choice: DeskCardChoice(label: yes, detail: nil, kind: .pick, writes: false),
                    chosen: connect.chosen == 0
                ) { answer(.go) }
                ChoiceRow(
                    number: 2,
                    choice: DeskCardChoice(
                        label: lang.t("Not now", "あとで"), detail: nil, kind: .pick, writes: false),
                    chosen: connect.chosen == 1
                ) { answer(.stop) }
            }
            .padding(.horizontal, -Space.x8)
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x8)
        .padding(.bottom, Space.x14)
    }

    private func failed(_ problem: String, remedy: String) -> some View {
        VStack(alignment: .leading, spacing: Space.x14) {
            HStack(alignment: .top, spacing: Space.x8) {
                Icon(.circleAlert, size: Size.largeIcon)
                    .foregroundStyle(theme.danger)
                    .frame(height: TextStyle.chat.lineHeight)
                Text(problem)
                    .text(.chat)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            buttons(no: lang.t("Not now", "あとで"), yes: remedy, busy: false)
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x8)
        .padding(.bottom, Space.x14)
    }
}
