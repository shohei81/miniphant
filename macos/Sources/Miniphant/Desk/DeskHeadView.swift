import MphantFFI
import SwiftUI

/// The line over a window that is not alone in its tab, or that shows something
/// one went to: the way back, whose it is and what it shows of it; under the
/// pointer, what splits and closes it.
struct DeskHeadView: View {
    let head: DeskHead
    /// Of what it shows beside a session's own screen.
    let icon: String?
    /// Its window is the one the keys are for.
    let focused: Bool
    /// There are others, and it has the keyboard now.
    let marked: Bool
    let onBack: () -> Void
    let onFocus: () -> Void
    let onSplit: (_ below: Bool) -> Void
    let onClose: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        HStack(spacing: Space.x6) {
            if let back = head.back {
                BackButton(back: back, tells: head.frame.width >= Self.roomy, action: onBack)
                theme.line.frame(width: 1, height: Space.x12)
                    .padding(.trailing, Space.x2)
            }
            if let icon = isSaid ? icon : head.icon ?? icon {
                AgentMark(icon: icon, size: Size.smallIcon)
                    .foregroundStyle(focused ? theme.ink : theme.secondary)
            }
            if let machine = head.machine { MachineName(machine) }
            if !isSaid, let number = head.number {
                Text(number)
                    .font(TextStyle.detail.font())
                    .monospacedDigit()
                    .foregroundStyle(theme.tertiary)
                    .fixedSize()
            }
            NameLine(spacing: Space.x6, tells: !isSaid && !detail.isEmpty) {
                Text(isSaid ? detail : head.name)
                    .font(TextStyle.detail.font(.medium))
                    .foregroundStyle(focused ? theme.ink : theme.secondary)
                    .truncationMode(isSaid ? .middle : .tail)
            } detail: {
                Text(detail)
                    .font(TextStyle.detail.font())
                    .foregroundStyle(focused ? theme.secondary : theme.tertiary)
                    .truncationMode(.middle)
            }
            if hovered {
                HStack(spacing: 0) {
                    button(.columns, lang.t("Split to the right", "右に分割")) { onSplit(false) }
                    button(.rows, lang.t("Split below", "下に分割")) { onSplit(true) }
                    button(.x, lang.t("Close the window", "ウィンドウを閉じる"), onClose)
                }
            }
        }
        .lineLimit(1)
        .padding(.leading, head.back == nil ? Space.x12 : Space.x6)
        .padding(.trailing, Space.x4)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .bottom) {
            if marked { theme.accent.frame(height: 1) } else { Line() }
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

    private var detail: String { head.detail.isEmpty ? head.branch ?? "" : head.detail }

    /// The way back names the session already: only what it shows of it is new.
    private var isSaid: Bool {
        guard let back = head.back, let number = head.number, !detail.isEmpty else { return false }
        return back.text == "\(number) \(head.name)"
    }

    /// Narrower heads leave out the key of the way back.
    private static let roomy: CGFloat = 360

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

/// `‹ 1 miniphant`: where `q` leads. Never cut.
private struct BackButton: View {
    let back: DeskWayBack
    /// There is room for its key.
    let tells: Bool
    let action: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        let words = lang.t("Back to \(back.text)", "\(back.text)に戻る")
        Button(action: action) {
            HStack(spacing: Space.x4) {
                Icon(.chevronLeft, size: Size.smallIcon)
                Text(back.text).font(TextStyle.detail.font())
                if tells, !back.key.isEmpty {
                    KeyLabel(keys: back.key, raised: hovered).padding(.leading, Space.x2)
                }
            }
            .foregroundStyle(hovered ? theme.ink : theme.secondary)
            .padding(.leading, Space.x2)
            .padding(.trailing, tells && !back.key.isEmpty ? Space.x2 : Space.x6)
            .frame(height: 22)
            .background(
                hovered ? theme.fill : .clear, in: RoundedRectangle(cornerRadius: Radius.small)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .fixedSize()
        .onHover { hovered = $0 }
        .help(back.key.isEmpty ? words : "\(words)  \(back.key)")
        .accessibilityLabel(words)
    }
}
