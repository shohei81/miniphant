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
    /// The width of the conversation around it.
    let column: CGFloat
    let rowHeight: CGFloat
    let onAway: () -> Void
    /// The live terminal, cut to the popup's rows: it gets just their height,
    /// and the column's width less 12 at both sides.
    @ViewBuilder let terminal: Terminal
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
                    KeyLabel(keys: "⌃w k")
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

/// What the agent writes right now: the rows of its terminal over its own
/// field, as they are.
struct DeskLiveCard<Terminal: View>: View {
    let rows: DeskRows
    let rowHeight: CGFloat
    /// As in the popup.
    @ViewBuilder let terminal: Terminal
    @Environment(\.theme) private var theme

    var body: some View {
        terminal
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .frame(height: CGFloat(rows.count) * rowHeight, alignment: .topLeading)
            .clipped()
            .padding(Space.x12)
            .overlay(
                RoundedRectangle(cornerRadius: Radius.panel)
                    .strokeBorder(theme.line, lineWidth: Size.line))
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
