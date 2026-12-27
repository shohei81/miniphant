import Foundation
import HubSession
import MphantFFI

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
        "\(it) cannot be reached. Check that it is on and online, then try again.",
        "\(it)につながりません。電源とネットワークを確認して、もう一度試してください。")
    let tooOld = lang.t(
        "Miniphant \(there) is too old. Update it there, then try again.",
        "\(there)Miniphantが古すぎます。更新してから、もう一度試してください。")
    switch error {
    case let error as LinkError:
        return linkProblem(error)
    case let error as EnrollError:
        return switch error {
        case .Link(let link): linkProblem(link)
        case .Used:
            lang.t(
                "This link is out of date. Each one works once, for 10 minutes.",
                "このリンクは期限切れです。リンクは10分間、1回だけ使えます。")
        case .Unreachable: unreachable
        case .HubTooOld: tooOld
        case .Failed(let reason): reason
        }
    case let error as AskError:
        return switch error {
        case .Refused: lang.t("\(it) refused", "\(it)が接続を拒否しました")
        case .TimedOut, .Unreachable:
            lang.t("\(it) did not answer", "\(it)から返事がありません")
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
        case .NotAHost: lang.t("That is not the name of a host.", "ホスト名ではありません。")
        case .NeedsPerson:
            lang.t(
                "\(it) was not signed in to in the terminal. Try again.",
                "ターミナルで\(it)へのサインインが完了していません。もう一度試してください。")
        case .HostKeyChanged:
            lang.t(
                "\(it) shows another SSH host key than before. Run ssh \(it) in a terminal: it says what to do.",
                "\(it)のSSHホスト鍵が以前と異なります。ターミナルで ssh \(it) を実行し、表示される説明に従ってください。")
        case .NoHub:
            lang.t(
                "Miniphant was not installed on \(it).", "\(it)にMiniphantをインストールできませんでした。")
        case .HubTooOld: tooOld
        case .HubStopped:
            lang.t(
                "Miniphant does not run on \(it) and could not be started.",
                "\(it)でMiniphantが動いておらず、起動もできませんでした。")
        case .ForwardingOff:
            lang.t(
                "\(it) forwards no connections over SSH (AllowTcpForwarding), so Miniphant there is out of reach.",
                "\(it)のSSHサーバーが転送を許可していないため（AllowTcpForwarding）、Miniphantに接続できません。")
        case .JoinAgain:
            lang.t(
                "\(it) no longer knows this Mac. Add it again.",
                "\(it)にこのMacが登録されていません。もう一度追加してください。")
        case .Failed(let reason), .Unreachable(let reason): "\(it): \(reason)"
        }
    default:
        return error.userMessage
    }
}

private func linkProblem(_ link: LinkError) -> String {
    let lang = L10n.now
    return switch link {
    case .Unknown, .Login:
        lang.t("This is not a link of Miniphant", "Miniphantのリンクではありません")
    case .Old:
        lang.t(
            "This link is of an older Miniphant. Update it on that machine, then make a new link there.",
            "古いMiniphantのリンクです。そのマシンのMiniphantを更新して、新しいリンクを作成してください。")
    case .Newer:
        lang.t(
            "This link is of a newer Miniphant. Update the app on this Mac first.",
            "新しいMiniphantのリンクです。先にこのMacのアプリを更新してください。")
    case .Invitation:
        lang.t("This link has to be added as a machine.", "このリンクはマシンの追加に使います。")
    }
}
