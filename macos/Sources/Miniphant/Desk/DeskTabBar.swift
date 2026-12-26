import MphantFFI
import SwiftUI

/// The tabs over the windows, sharing the width up to a reading size each.
struct DeskTabBar: View {
    let tabs: [DeskTab]
    let onSelect: (Int) -> Void
    let onClose: (Int) -> Void
    @Environment(\.theme) private var theme

    static let height: CGFloat = 36

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.x4) {
                ForEach(tabs.indices, id: \.self) { index in
                    TabView(
                        tab: tabs[index], select: { onSelect(index) }, close: { onClose(index) }
                    )
                    .frame(maxWidth: 220)
                }
            }
            .padding(.horizontal, Space.x6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            Line()
        }
        .frame(height: Self.height)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
    }

    private struct TabView: View {
        let tab: DeskTab
        let select: () -> Void
        let close: () -> Void
        @Environment(\.appLanguage) private var lang
        @Environment(\.theme) private var theme
        @ViewState private var hovered = false

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: Radius.row)
            Button(action: select) {
                HStack(spacing: Space.x6) {
                    if let icon = tab.icon { AgentMark(icon: icon, size: Size.smallIcon) }
                    Text(tab.title)
                        .font(TextStyle.body.font(tab.current ? .medium : .regular))
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .foregroundStyle(tab.current ? theme.ink : theme.secondary)
                .frame(maxWidth: .infinity)
                // The slot at the right holds the dot or, under the
                // pointer, the close button; one as wide keeps the title
                // in the middle.
                .padding(.horizontal, Space.x24)
                .frame(height: Size.tab)
                .background(tab.current || hovered ? theme.fill : .clear, in: shape)
                .contentShape(shape)
            }
            .buttonStyle(.plain)
            .overlay(alignment: .trailing) {
                ZStack {
                    if hovered {
                        Button(action: close) {
                            Icon(.x, size: Size.smallIcon)
                                .foregroundStyle(theme.secondary)
                                .frame(width: Space.x18, height: Space.x18)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(lang.t("Close tab", "タブを閉じる"))
                        .accessibilityHidden(true)
                    } else if tab.waiting {
                        AttentionDot().accessibilityHidden(true)
                    }
                }
                .frame(width: Space.x24)
            }
            .onHover { hovered = $0 }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(tab.title)
            .accessibilityValue(tab.waiting ? lang.t("waits for you", "待っています") : "")
            .accessibilityAddTraits(tab.current ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction(.default, select)
            .accessibilityAction(named: lang.t("Close tab", "タブを閉じる"), close)
        }
    }
}
