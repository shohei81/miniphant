import MphantFFI
import SwiftUI

/// A question in the middle of the window, with numbered answers: what becomes
/// of the working tree of a session that is to end, and what the user is asked
/// or told about their devices.
struct AskCardView: View {
    let card: DeskAskCard
    /// Leaves the question; without it one of the answers has to be given.
    var cancel: (() -> Void)?
    /// With the place of the answer, from 0.
    let answer: (Int) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    private static let lines = 10

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            HStack(alignment: .top, spacing: Space.x8) {
                AgentMark(icon: card.icon, size: Size.largeIcon)
                    .foregroundStyle(theme.secondary)
                    .frame(height: TextStyle.name.lineHeight)
                Text(card.title)
                    .text(.name, .semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
            if let text = card.text {
                let words = Text(text)
                    .text(.chat)
                    .foregroundStyle(theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                // The names of many sessions scroll.
                if text.count(where: \.isNewline) < Self.lines {
                    words
                } else {
                    ScrollView { words }
                        .frame(height: CGFloat(Self.lines) * TextStyle.chat.lineHeight)
                }
            }
            VStack(spacing: 0) {
                ForEach(card.choices.indices, id: \.self) { index in
                    ChoiceRow(
                        number: index + 1, choice: card.choices[index],
                        chosen: index == card.chosen.map(Int.init)
                    ) { answer(index) }
                }
            }
            .padding(.horizontal, -Space.x8)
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
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(card.title)
        .announced([card.title, card.text].compactMap { $0 }.joined(separator: " "))
    }
}
