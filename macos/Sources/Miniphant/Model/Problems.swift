import Foundation
import HubSession
import MphantFFI

extension Error {
    /// The sentence to show, in the app's language. What the system or a program
    /// says of it stands under `:messages`.
    var told: String {
        switch self {
        case let error as HubError: error.message
        case let error as LocalHub.Problem: error.message
        case let error as EarlierKeychain.Failure: error.localizedDescription
        default: explainFailure(said: localizedDescription)
        }
    }
}

/// Whether a machine did not answer at all, for which macOS may be the reason.
func isUnreached(_ error: any Error) -> Bool {
    switch error {
    case HostError.Unreachable, EnrollError.Unreachable, AskError.Unreachable: true
    default: false
    }
}

/// Why a machine was not added, in a sentence for the user. `name` is the
/// machine's, when it is known before it answered.
@MainActor
func connectProblem(_ error: any Error, name: String?) -> String {
    let lang = L10n.now
    let it = name ?? lang.t("The machine", "マシン")
    let there = name.map { lang.t("on \($0)", "\($0)の") } ?? lang.t("there", "接続先の")
    let unreachable = lang.t(
        "Check that \(it) is on and online, then try again: it is silent.",
        "\(it)の電源とネットワークを確認して、もう一度試してください。応答がありません。")
    let tooOld = lang.t(
        "Update Miniphant \(there), then try again: this app is newer.",
        "\(there)Miniphantを更新してから、もう一度試してください。このアプリより古いバージョンです。")
    switch error {
    case let error as LinkError:
        return linkProblem(error)
    case let error as EnrollError:
        return switch error {
        case .Link(let link): linkProblem(link)
        case .Used:
            lang.t(
                "Make a new link there: each works once, for 10 minutes.",
                "相手のマシンで新しいリンクを作ってください。リンクは10分間、1回だけ使えます。")
        case .Unreachable: unreachable
        case .HubTooOld: tooOld
        case .Failed(let reason): reason
        }
    case let error as AskError:
        return switch error {
        case .Refused: lang.t("\(it) refused", "\(it)が接続を拒否しました")
        case .TimedOut, .Unreachable:
            lang.t(
                "Allow it on the screen of \(it), then try again.",
                "\(it)の画面で許可してから、もう一度試してください。")
        case .Busy:
            lang.t(
                "Another machine is asking \(it) now. Try again in a minute.",
                "\(it)は別のマシンに応答中です。1分ほど待ってから試してください。")
        case .Untrusted:
            lang.t(
                "What answered is not \(it) for certain, so nothing was sent to it.",
                "応答した相手が\(it)だと確認できないため、何も送信していません。")
        case .Withdrawn: ""
        }
    case let error as HostError:
        return switch error {
        case .NotAHost:
            lang.t(
                "Type a host as ssh takes it, e.g. studio.local.",
                "sshで使えるホスト名を入力してください（例: studio.local）。")
        case .NeedsPerson:
            lang.t(
                "Try again to sign in to \(it) in the terminal.",
                "もう一度試して、ターミナルで\(it)へのサインインを完了してください。")
        case .HostKeyChanged:
            lang.t(
                "\(it) shows another SSH host key than before. Run ssh \(it) in a terminal: it says what to do.",
                "\(it)のSSHホスト鍵が以前と異なります。ターミナルで ssh \(it) を実行し、表示される説明に従ってください。")
        case .NoHub:
            lang.t(
                "Try again to install Miniphant on \(it).",
                "もう一度試して、\(it)にMiniphantをインストールしてください。")
        case .HubTooOld: tooOld
        case .HubStopped:
            lang.t(
                "Start mphd on \(it), then try again.",
                "\(it)で mphd を起動してから、もう一度試してください。")
        case .ForwardingOff:
            lang.t(
                "Set “AllowTcpForwarding yes” in the sshd_config of \(it), then try again.",
                "\(it)の sshd_config で「AllowTcpForwarding yes」を設定してから、もう一度試してください。")
        case .HungUp:
            lang.t(
                "Let your user sign in over SSH on \(it), then try again: it hung up. On a Mac: System Settings › General › Sharing › Remote Login.",
                "\(it)で自分のユーザーのSSHログインを許可してから、もう一度試してください。サインイン中に切断されました。Macでは「システム設定 › 一般 › 共有 › リモートログイン」で許可できます。")
        case .JoinAgain:
            lang.t(
                "Add \(it) again: this Mac was removed there.",
                "\(it)をもう一度追加してください。このMacは相手側で削除されています。")
        case .Failed(let reason), .Unreachable(let reason): "\(it): \(reason)"
        }
    default:
        return error.told
    }
}

private func linkProblem(_ link: LinkError) -> String {
    let lang = L10n.now
    return switch link {
    case .Unknown, .Login:
        lang.t(
            "Copy the link of “Add a phone or computer” there, or the one “mphd pair” prints.",
            "相手のマシンで「スマートフォンやパソコンを追加」か「mphd pair」のリンクをコピーしてください。")
    case .Old:
        lang.t(
            "Update Miniphant on that machine, then make a new link there: this one is of an older version.",
            "そのマシンのMiniphantを更新して、新しいリンクを作成してください。古いバージョンのリンクです。")
    case .Newer:
        lang.t(
            "Update the app on this Mac first: this link is of a newer Miniphant.",
            "先にこのMacのアプリを更新してください。新しいMiniphantのリンクです。")
    case .Invitation:
        lang.t("This link has to be added as a machine.", "このリンクはマシンの追加に使います。")
    }
}
