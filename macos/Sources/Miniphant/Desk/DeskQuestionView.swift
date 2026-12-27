import MphantFFI
import SwiftUI

/// What the agent asks, in the composer's place: whether it may do something,
/// or a question; the command it is about, all of it; and its answers under
/// their numbers. An answer of the user's own words has its field below.
struct DeskQuestionView<Words: View>: View {
    let card: DeskQuestionCard
    /// It has the keyboard.
    let focused: Bool
    /// How tall it may be, its edges included.
    let room: AskedLayout.Room
    let move: DeskModel.CardMove?
    let onChoice: (Int) -> Void
    /// The field for the user's own words, while one is written.
    @ViewBuilder let words: Words
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        AskedView(
            name: [card.title ?? "", card.text, card.code ?? ""].joined(separator: "\n"),
            choices: card.choices, chosen: Int(card.chosen), keys: card.scrollKeys, move: move,
            room: .init(usual: room.usual - Space.x14 * 2, most: room.most - Space.x14 * 2),
            pick: onChoice
        ) {
            heading
            if card.cut { cutNote }
        } matter: {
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
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, Space.x12)
                    .padding(.vertical, Space.x8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(theme.code, in: RoundedRectangle(cornerRadius: Radius.row))
            }
        } foot: {
            words
            HStack(spacing: Space.x6) {
                KeyLabel(keys: card.writing ? "esc" : "⇥")
                Text(
                    card.writing
                        ? lang.t("Another answer", "ほかの回答")
                        : lang.t("\(card.agent)'s own dialog", "\(card.agent)の画面で答える")
                )
                .fixedSize(horizontal: false, vertical: true)
            }
            .font(TextStyle.detail.font())
            .foregroundStyle(theme.secondary)
            .frame(maxWidth: .infinity, minHeight: Space.x20, alignment: .trailing)
        }
        .padding(.horizontal, Space.x14)
        .padding(.vertical, Space.x14)
        .panel()
        .holdsKeyboard(focused, radius: Radius.panel)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }

    /// The agent's name only where all of the title is beside it.
    private var heading: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.x8) {
                titled.fixedSize()
                Spacer(minLength: Space.x8)
                HStack(spacing: Space.x6) {
                    AgentMark(icon: card.agentIcon, size: Size.smallIcon)
                    Text(card.agent).font(TextStyle.detail.font())
                }
                .foregroundStyle(theme.secondary)
                .fixedSize()
            }
            titled
        }
    }

    /// It stands over what scrolls, so that nobody answers without it.
    private var cutNote: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            Icon(.triangleAlert)
                .foregroundStyle(theme.attention)
                .frame(height: TextStyle.body.lineHeight)
            Text(
                lang.t(
                    "Not all of it is shown: look at the agent's own screen",
                    "全体は表示されていません。エージェントの画面で確認してください")
            )
            .text(.body)
            .foregroundStyle(theme.ink)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, Space.x12)
        .padding(.vertical, Space.x8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay {
            RoundedRectangle(cornerRadius: Radius.row)
                .strokeBorder(theme.attention, lineWidth: Size.line)
        }
        .padding(.top, AskedLayout.gap)
        .accessibilityElement(children: .combine)
    }

    private var titled: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            Icon(card.icon, size: Size.largeIcon)
                .foregroundStyle(card.kind == .approval ? theme.attention : theme.secondary)
                .frame(height: TextStyle.name.lineHeight)
            Text(title)
                .text(.name, .semibold)
                .foregroundStyle(theme.ink)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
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
                    let said = Text(label)
                        .text(.name)
                        .foregroundStyle(
                            choice.kind == .deny
                                ? theme.danger : choice.writes ? theme.secondary : theme.ink
                        )
                    let whole = said.fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignment(.leading)
                    if recommended {
                        ViewThatFits(in: .horizontal) {
                            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                                said.fixedSize()
                                tag
                            }
                            VStack(alignment: .leading, spacing: 0) {
                                whole
                                tag.padding(.bottom, Space.x4)
                            }
                        }
                    } else {
                        whole
                    }
                    if let detail = choice.detail {
                        Text(detail)
                            .text(.detail)
                            .foregroundStyle(theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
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

    private var tag: some View {
        Text(lang.t("Recommended", "おすすめ"))
            .font(TextStyle.detail.font())
            .foregroundStyle(theme.secondary)
            .padding(.horizontal, Space.x6)
            .frame(height: Space.x18)
            .background(
                chosen ? theme.raised : theme.fill,
                in: RoundedRectangle(cornerRadius: Radius.small)
            )
            .fixedSize()
    }
}
