import MphantFFI
import SwiftUI

/// Another machine wants in, over everything: who, the number both screens
/// show, and what can be said to it. No answer is chosen from the start.
struct RequestCardView: View {
    let card: DeskRequestCard
    let answer: (DeskJoinAnswer) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: Space.x12) {
            Badge(icon: card.icon)
            Text(title)
                .text(.title, .semibold)
                .lineLimit(2)
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            Digits(number: card.number)
            Text(lang.t("Is this number on its screen?", "相手の画面にも同じ数字が出ていますか？"))
                .text(.name)
                .foregroundStyle(theme.secondary)
            VStack(spacing: 0) {
                ForEach(answers.indices, id: \.self) { index in
                    ChoiceRow(number: index + 1, choice: answers[index].shown, chosen: false) {
                        answer(answers[index].says)
                    }
                }
            }
            .padding(.horizontal, -Space.x8)
            if card.more > 0 {
                DetailText(lang.t("\(card.more) more waiting", "ほか\(card.more)台が待っています"))
            }
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x20)
        .padding(.bottom, Space.x14)
        .frame(width: Size.requestCard)
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(title)
        .announced(title)
    }

    private var title: String {
        lang.t("\(card.name) wants to connect", "\(card.name)が接続を求めています")
    }

    private var answers: [(says: DeskJoinAnswer, shown: DeskCardChoice)] {
        let (it, here) = (card.name, card.machine)
        var answers: [(DeskJoinAnswer, DeskCardChoice)] = []
        if card.joins {
            answers.append(
                (
                    .own,
                    DeskCardChoice(
                        label: lang.t("It is mine", "自分のデバイスです"),
                        detail: lang.t(
                            "Then each of your devices opens the sessions of both.",
                            "お互いのマシンを、すべての自分のデバイスから開けるようになります。"),
                        kind: .allowMore, writes: false)
                ))
        }
        answers.append(
            (
                .allow,
                DeskCardChoice(
                    label: card.joins
                        ? lang.t("Only let it in", "接続だけ許可") : lang.t("Allow", "許可"),
                    detail: lang.t(
                        "\(it) may type in the sessions of \(here)",
                        "\(it)から\(here)のセッションを操作できます"),
                    kind: .allow, writes: false)
            ))
        if card.both {
            answers.append(
                (
                    .allowBoth,
                    DeskCardChoice(
                        label: lang.t("Allow both ways", "双方向で許可"),
                        detail: lang.t(
                            "\(here) may also type in the sessions of \(it)",
                            "\(here)からも\(it)のセッションを操作できます"),
                        kind: .allowMore, writes: false)
                ))
        }
        answers.append(
            (
                .refuse,
                DeskCardChoice(
                    label: lang.t("Refuse", "拒否"), detail: nil, kind: .deny, writes: false)
            ))
        return answers.map { (says: $0.0, shown: $0.1) }
    }
}
