import MphantFFI
import SwiftUI

/// What the agent asks, in the composer's place: whether it may do something,
/// or a question; the command it is about; and its answers under their
/// numbers. An answer of the user's own words has its field below.
struct DeskQuestionView<Words: View>: View {
    let card: DeskQuestionCard
    /// It has the keyboard.
    let focused: Bool
    let onChoice: (Int) -> Void
    /// The field for the user's own words, while one is written.
    @ViewBuilder let words: Words
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            heading
            if !card.text.isEmpty {
                // The blank lines of the agent's own dialog only push the
                // answers down.
                Text(card.text.split(separator: "\n").joined(separator: "\n"))
                    .text(.chat)
                    .foregroundStyle(theme.ink)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let code = card.code {
                Text(code)
                    .mono()
                    .lineLimit(12)
                    .textSelection(.enabled)
                    .padding(.horizontal, Space.x12)
                    .padding(.vertical, Space.x8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
            }
            VStack(spacing: 0) {
                ForEach(card.choices.indices, id: \.self) { index in
                    ChoiceRow(
                        number: index + 1, choice: card.choices[index],
                        chosen: index == Int(card.chosen)
                    ) { onChoice(index) }
                }
            }
            // The keys stand under the text, their rows' faces around them.
            .padding(.horizontal, -Space.x8)
            words
            HStack(spacing: Space.x6) {
                Spacer()
                KeyLabel(keys: card.writing ? "esc" : "⇥")
                Text(
                    card.writing
                        ? lang.t("Another answer", "ほかの回答")
                        : lang.t("\(card.agent)'s own dialog", "\(card.agent)の画面で答える")
                )
                .fixedSize()
            }
            .font(TextStyle.detail.font())
            .foregroundStyle(theme.secondary)
            .frame(height: Space.x20)
        }
        .padding(.horizontal, Space.x14)
        .padding(.vertical, Space.x14)
        .panel()
        .holdsKeyboard(focused, radius: Radius.panel)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }

    private var heading: some View {
        HStack(spacing: Space.x8) {
            Icon(card.icon, size: Size.largeIcon)
                .foregroundStyle(card.kind == .approval ? theme.attention : theme.secondary)
            Text(title)
                .text(.name, .semibold)
                .foregroundStyle(theme.ink)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: Space.x8)
            HStack(spacing: Space.x6) {
                AgentMark(icon: card.agentIcon, size: Size.smallIcon)
                Text(card.agent).font(TextStyle.detail.font())
            }
            .foregroundStyle(theme.secondary)
            .fixedSize()
        }
    }

    private var title: String {
        card.title
            ?? (card.kind == .approval
                ? lang.t("Permission", "許可の確認") : lang.t("Question", "質問"))
    }
}

struct ChoiceRow: View {
    let number: Int
    let choice: DeskCardChoice
    let chosen: Bool
    let pick: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    /// Agents say in the answer itself that they recommend it.
    static func read(_ label: String) -> (label: String, recommended: Bool) {
        guard let said = label.range(of: "(recommended)", options: [.caseInsensitive, .backwards])
        else { return (label, false) }
        var label = label
        label.removeSubrange(said)
        return (label.trimmingCharacters(in: .whitespaces), true)
    }

    var body: some View {
        Button(action: pick) {
            HStack(alignment: .top, spacing: Space.x10) {
                KeyLabel(keys: "\(number)", sought: true, raised: chosen)
                    .padding(.top, Space.x2)
                VStack(alignment: .leading, spacing: 0) {
                    let (label, recommended) = Self.read(choice.label)
                    HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                        Text(label)
                            .text(.name)
                            .foregroundStyle(
                                choice.kind == .deny
                                    ? theme.danger : choice.writes ? theme.secondary : theme.ink
                            )
                            .lineLimit(3)
                            .multilineTextAlignment(.leading)
                        if recommended {
                            Text(lang.t("Recommended", "おすすめ"))
                                .font(TextStyle.detail.font())
                                .foregroundStyle(theme.secondary)
                                .padding(.horizontal, Space.x6)
                                .frame(height: Space.x18)
                                .background(
                                    chosen ? theme.raised : theme.fill,
                                    in: RoundedRectangle(cornerRadius: Radius.small))
                        }
                    }
                    if let detail = choice.detail {
                        Text(detail)
                            .text(.detail)
                            .foregroundStyle(theme.secondary)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                            .padding(.bottom, 3)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, -Space.x2)
            .padding(.vertical, 5)
            .rowFace(selected: hovered, chosen: chosen)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
    }
}
