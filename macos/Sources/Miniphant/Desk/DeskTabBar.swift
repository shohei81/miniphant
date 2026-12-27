import MphantFFI
import SwiftUI

/// The tabs over the windows, sharing the width up to a reading size each.
/// Those there is no room for are a number at the ends.
struct DeskTabBar: View {
    let tabs: [DeskTab]
    let before: DeskMoreTabs
    let after: DeskMoreTabs
    /// How many tabs there is room for.
    let onRoom: (Int) -> Void
    let onSelect: (Int) -> Void
    let onClose: (Int) -> Void

    static let height: CGFloat = 36

    var body: some View {
        VStack(spacing: 0) {
            GeometryReader { area in
                let shown = tabs.indices.filter { tabs[$0].shown }
                HStack(spacing: Space.x4) {
                    if before.count > 0, let first = shown.first {
                        MoreTabs(more: before, tabs: tabs, range: 0..<first, select: onSelect)
                    }
                    ForEach(shown, id: \.self) { index in
                        TabView(
                            tab: tabs[index], select: { onSelect(index) },
                            close: { onClose(index) }
                        )
                        .frame(maxWidth: 220)
                    }
                    if after.count > 0, let last = shown.last {
                        MoreTabs(
                            more: after, tabs: tabs, range: last + 1..<tabs.count, after: true,
                            select: onSelect)
                    }
                }
                .padding(.horizontal, Space.x6)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                .onChange(of: Self.room(for: tabs.count, in: area.size.width), initial: true) {
                    onRoom($1)
                }
            }
            Line()
        }
        .frame(height: Self.height)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
    }

    /// How many of so many tabs stand beside each other, each wide enough to
    /// be read; not all of them leave room for the numbers at the ends.
    static func room(for count: Int, in width: CGFloat) -> Int {
        let width = width - 2 * Space.x6
        let fit = { (width: CGFloat) in max(1, Int((width + Space.x4) / (120 + Space.x4))) }
        let all = fit(width)
        return all >= count ? all : fit(width - 2 * (MoreTabs.width + Space.x4))
    }

    /// The tabs there is no room for on one side: how many, and whether one of
    /// them waits. A click goes to the nearest, a menu to each.
    private struct MoreTabs: View {
        static let width: CGFloat = 44

        let more: DeskMoreTabs
        let tabs: [DeskTab]
        let range: Range<Int>
        var after = false
        let select: (Int) -> Void
        @Environment(\.appLanguage) private var lang
        @Environment(\.theme) private var theme
        @ViewState private var hovered = false

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: Radius.row)
            let words = lang.t("\(more.count) more tabs", "ほか\(more.count)個のタブ")
            Button {
                select(after ? range.lowerBound : range.upperBound - 1)
            } label: {
                HStack(spacing: Space.x2) {
                    if !after { Icon(.chevronLeft, size: Size.smallIcon) }
                    Text("\(more.count)")
                        .font(TextStyle.detail.font())
                        .monospacedDigit()
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                    if after { Icon(.chevronRight, size: Size.smallIcon) }
                }
                .foregroundStyle(hovered ? theme.ink : theme.secondary)
                .frame(width: Self.width, height: Size.tab)
                .background(hovered ? theme.fill : .clear, in: shape)
                .contentShape(shape)
            }
            .buttonStyle(.plain)
            .overlay(alignment: after ? .topTrailing : .topLeading) {
                if more.waiting { AttentionDot().accessibilityHidden(true) }
            }
            .onHover { hovered = $0 }
            .help(words)
            .contextMenu {
                ForEach(range, id: \.self) { index in
                    Button(
                        [tabs[index].number, tabs[index].title].compactMap { $0 }
                            .joined(separator: " ")
                    ) { select(index) }
                }
            }
            .accessibilityLabel(words)
            .accessibilityValue(more.waiting ? lang.t("waits for you", "待っています") : "")
        }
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
                    if let number = tab.number {
                        Text(number)
                            .font(TextStyle.body.font())
                            .monospacedDigit()
                            .foregroundStyle(theme.tertiary)
                            .fixedSize()
                    }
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
            .accessibilityLabel([tab.number, tab.title].compactMap { $0 }.joined(separator: " "))
            .accessibilityValue(tab.waiting ? lang.t("waits for you", "待っています") : "")
            .accessibilityAddTraits(tab.current ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction(.default, select)
            .accessibilityAction(named: lang.t("Close tab", "タブを閉じる"), close)
        }
    }
}
