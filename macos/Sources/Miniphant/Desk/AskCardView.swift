import MphantFFI
import SwiftUI

/// A question in the middle of the window, with numbered answers: what becomes
/// of the working tree of a session that is to end, and what the user is asked
/// or told about their devices.
struct AskCardView: View {
    let card: DeskAskCard
    let move: DeskModel.CardMove?
    /// Leaves the question; without it one of the answers has to be given.
    var cancel: (() -> Void)?
    /// With the place of the answer, from 0.
    let answer: (Int) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        AskedView(
            name: [card.title, card.text ?? ""].joined(separator: "\n"),
            choices: card.choices, chosen: card.chosen.map(Int.init), keys: card.scrollKeys,
            move: move, pick: answer
        ) {
            HStack(alignment: .top, spacing: Space.x8) {
                AgentMark(icon: card.icon, size: Size.largeIcon)
                    .foregroundStyle(theme.secondary)
                    .frame(height: TextStyle.name.lineHeight)
                Text(card.title)
                    .text(.name, .semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
        } matter: {
            if let text = card.text {
                Text(text)
                    .text(.chat)
                    .foregroundStyle(theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } foot: {
            if let cancel {
                Button(action: cancel) {
                    HStack(spacing: Space.x6) {
                        KeyLabel(keys: "esc")
                        Text(lang.t("Cancel", "キャンセル"))
                    }
                    .font(TextStyle.detail.font())
                    .foregroundStyle(theme.secondary)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x16)
        .padding(.bottom, Space.x14)
        .frame(width: Size.requestCard)
        .panel(floats: true)
        .padding(.vertical, Space.x12)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(card.title)
        .announced([card.title, card.text].compactMap { $0 }.joined(separator: " "))
    }
}
