import MphantFFI
import SwiftUI

/// The line over a window that is not alone in its tab: whose it is and what
/// it shows of it; under the pointer, what splits and closes it.
struct DeskHeadView: View {
    let head: DeskHead
    /// The window has the keyboard.
    let focused: Bool
    let onFocus: () -> Void
    let onSplit: (_ below: Bool) -> Void
    let onClose: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        HStack(spacing: Space.x6) {
            if let icon = head.icon {
                AgentMark(icon: icon, size: Size.smallIcon)
                    .foregroundStyle(focused ? theme.ink : theme.secondary)
            }
            Text(head.name)
                .font(TextStyle.detail.font(.medium))
                .foregroundStyle(focused ? theme.ink : theme.secondary)
                .layoutPriority(1)
            Text(head.detail.isEmpty ? head.branch ?? "" : head.detail)
                .font(TextStyle.detail.font())
                .foregroundStyle(focused ? theme.secondary : theme.tertiary)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
            if hovered {
                HStack(spacing: 0) {
                    button(.columns, lang.t("Split to the right", "右に分割")) { onSplit(false) }
                    button(.rows, lang.t("Split below", "下に分割")) { onSplit(true) }
                    button(.x, lang.t("Close the window", "ウィンドウを閉じる"), onClose)
                }
            }
        }
        .lineLimit(1)
        .padding(.leading, Space.x12)
        .padding(.trailing, Space.x4)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .bottom) {
            if focused { theme.accent.frame(height: 1) } else { Line() }
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: onFocus)
        .onHover { hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isHeader)
        .accessibilityAction(named: lang.t("Split to the right", "右に分割")) { onSplit(false) }
        .accessibilityAction(named: lang.t("Split below", "下に分割")) { onSplit(true) }
        .accessibilityAction(named: lang.t("Close the window", "ウィンドウを閉じる"), onClose)
    }

    private func button(_ icon: Glyph, _ label: String, _ action: @escaping () -> Void)
        -> some View
    {
        Button(action: action) {
            Icon(icon, size: Size.smallIcon)
                .foregroundStyle(theme.secondary)
                .frame(width: Space.x24, height: Space.x24)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
    }
}
