import MphantFFI
import SwiftUI

extension DeskRows {
    var count: Int { Int(bottom) - Int(top) + 1 }
}

/// What the agent opened itself, as its real terminal cut to the rows that
/// belong to it. It covers the window it is shown in; a click beside the
/// panel closes it.
struct DeskPopupView<Terminal: View>: View {
    let popup: DeskPopup
    /// The mark of the agent.
    let icon: String?
    /// The keys that lead out of it, in symbols.
    let leave: String?
    /// The width of the conversation around it.
    let column: CGFloat
    let rowHeight: CGFloat
    let onAway: () -> Void
    /// The live terminal, cut to the popup's rows: it gets just their height,
    /// and the column's width less 12 at both sides.
    @ViewBuilder let terminal: Terminal
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        ZStack(alignment: popup.whole ? .center : .bottom) {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture(perform: onAway)
                .accessibilityHidden(true)
            VStack(spacing: 0) {
                HStack(spacing: Space.x6) {
                    if let icon { AgentMark(icon: icon, size: Size.smallIcon) }
                    Text(popup.title)
                        .font(TextStyle.label.font(.semibold))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityAddTraits(.isHeader)
                    if let leave {
                        Button(action: onAway) { KeyLabel(keys: leave) }
                            .buttonStyle(.plain)
                            .focusable(false)
                            .accessibilityLabel(lang.t("Close", "閉じる"))
                    }
                }
                .foregroundStyle(theme.secondary)
                .frame(height: Size.row)
                terminal
                    .frame(
                        width: column - Space.x12 * 2,
                        height: CGFloat(popup.rows.count) * rowHeight, alignment: .topLeading
                    )
                    .clipped()
                    .padding(.top, Space.x4)
                    .padding(.bottom, Space.x12)
            }
            .padding(.horizontal, Space.x12)
            .frame(width: column)
            .panel(floats: true, ground: theme.background)
            .padding(.bottom, popup.whole ? 0 : Space.x16)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(popup.title)
            .accessibilityAddTraits(.isModal)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// How many subagents are at work, or what is served for the session, which leads there.
struct DeskCrewLine: View {
    var icon = Glyph.bot
    let text: String
    let action: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.x8) {
                Icon(icon)
                Text(text).text(.step).lineLimit(1)
                Icon(.chevronRight, size: Size.smallIcon)
            }
            .foregroundStyle(theme.secondary)
            .padding(.horizontal, Space.x8)
            .frame(height: 28)
            .background(
                hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.row)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 }
        // Its icon stands under that of the activity.
        .padding(.leading, -Space.x8)
        .padding(.vertical, -Space.x4)
        .accessibilityLabel(text)
    }
}

/// That the agent shows something of its own, over the composer: a click opens
/// it, as the key in it does.
struct DeskNoticeLine: View {
    let notice: DeskMessage
    let action: () -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        Button(action: action) {
            KeyedText(text: notice.text, keys: notice.keys)
                .foregroundStyle(notice.error ? theme.danger : theme.secondary)
                .padding(.horizontal, Space.x8)
                .frame(height: 28)
                .background(
                    hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.row)
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 }
        .padding(.leading, -Space.x8)
        .padding(.vertical, -Space.x4)
    }
}

/// What the agent says it does, while it does it.
struct DeskActivityLine: View {
    let text: String
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x10) {
            Spinner().accessibilityHidden(true)
            Text(text)
                .text(.step)
                // Its seconds count without moving the rest.
                .monospacedDigit()
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .accessibilityElement(children: .combine)
    }
}
