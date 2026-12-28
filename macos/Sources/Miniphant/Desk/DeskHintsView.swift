import MphantFFI
import SwiftUI

/// What may follow the keys typed so far, over the status line: read down
/// each column, then on to the next.
struct DeskHintsView: View {
    let hints: [DeskHint]
    @Environment(\.theme) private var theme

    var body: some View {
        let iconed = hints.contains { $0.icon != nil }
        VStack(spacing: 0) {
            Line()
            HintColumns {
                ForEach(hints.indices, id: \.self) { index in
                    item(hints[index], iconed: iconed)
                }
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x10)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.raised)
        .accessibilityElement(children: .contain)
    }

    /// `iconed`: some hint has an icon, so every one keeps the place of it.
    private func item(_ hint: DeskHint, iconed: Bool) -> some View {
        HStack(spacing: Space.x10) {
            KeyText(keys: hint.shown)
                .foregroundStyle(theme.accent)
                .frame(minWidth: 22, alignment: .leading)
            if iconed { Icon(hint.icon ?? "").foregroundStyle(theme.secondary) }
            // A group leads on to more keys.
            Text(hint.group ? "\(hint.text)…" : hint.text)
                .font(TextStyle.body.font())
                .foregroundStyle(hint.group ? theme.magenta : theme.ink)
                .lineLimit(1)
        }
        .frame(height: Space.x24)
        .accessibilityElement(children: .combine)
    }
}

/// Keys in symbols, `␣an`, on one cap, which is not there without any.
struct KeyLabel: View {
    let keys: String
    /// The key is what one looks for here, not an aside to what it does.
    var sought = false
    /// On a row the keyboard chose, whose ground is that of the cap.
    var raised = false
    @Environment(\.theme) private var theme

    private static let side: CGFloat = 5

    var body: some View {
        if !keys.isEmpty {
            KeyText(keys: keys)
                .foregroundStyle(sought || raised ? theme.secondary : theme.tertiary)
                .padding(.horizontal, Self.side)
                .frame(minWidth: Space.x18)
                .frame(height: Space.x18)
                .background(
                    raised ? theme.raised : theme.fill,
                    in: RoundedRectangle(cornerRadius: Radius.small))
        }
    }
}

/// A sentence on one line with the keys it names in caps. Where there is little
/// room its beginning is cut, never a key.
struct KeyedText: View {
    let text: String
    let keys: [DeskSpan]

    var body: some View {
        let parts = Self.parts(of: text, keys: keys)
        HStack(spacing: Space.x6) {
            ForEach(parts.indices, id: \.self) { index in
                switch parts[index] {
                case .words(let words):
                    Text(words)
                        .font(TextStyle.detail.font())
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .layoutPriority(index == 0 ? 0 : 1)
                case .keys(let keys): KeyLabel(keys: keys, sought: true)
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
    }

    enum Part: Equatable {
        case words(String)
        case keys(String)
    }

    /// The caps stand apart from the words by themselves.
    nonisolated static func parts(of text: String, keys: [DeskSpan]) -> [Part] {
        let all = Array(text)
        var parts: [Part] = []
        var at = 0
        func add(_ range: Range<Int>, _ part: (String) -> Part) {
            let words = String(all[range]).trimmingCharacters(in: .whitespaces)
            if !words.isEmpty { parts.append(part(words)) }
        }
        for key in keys {
            let from = min(max(at, Int(key.start)), all.count)
            let to = min(max(from, Int(key.end)), all.count)
            add(at..<from, Part.words)
            add(from..<to, Part.keys)
            at = to
        }
        add(at..<all.count, Part.words)
        return parts
    }
}

/// A key that counts now, and what it does. A click does the same.
struct MomentView: View {
    let key: DeskMomentKey
    let onRun: (String) -> Void
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        let lit = hovered && !key.command.isEmpty
        Button {
            onRun(key.command)
        } label: {
            HStack(spacing: Space.x6) {
                if !key.shown.isEmpty { KeyLabel(keys: key.shown, sought: lit) }
                Text(key.text)
                    .font(TextStyle.detail.font())
                    .foregroundStyle(lit ? theme.ink : theme.tertiary)
                    .lineLimit(1)
            }
            .fixedSize()
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .allowsHitTesting(!key.command.isEmpty)
        .onHover { hovered = $0 }
    }
}

/// Keys in symbols, in the system's font. Space is drawn: the sign fonts have
/// for it is hardly seen.
struct KeyText: View {
    let keys: String
    @Environment(\.appLanguage) private var lang

    private static let size: CGFloat = 12
    private static let tracking: CGFloat = 0.72
    /// After a Space.
    private static let gap: CGFloat = 3
    private static let space: Character = "␣"

    var body: some View {
        HStack(spacing: Self.gap) {
            ForEach(Array(parts.enumerated()), id: \.offset) { _, part in
                if let part {
                    Text(part)
                        .font(.system(size: Self.size))
                        .tracking(Self.tracking)
                        .lineLimit(1)
                } else {
                    Icon(.keySpace, size: Self.size)
                }
            }
        }
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.words(keys, lang))
    }

    /// Without the sign for Space.
    static func words(_ keys: String, _ lang: AppLanguage.ResolvedLanguage) -> String {
        keys.replacingOccurrences(of: String(space), with: lang.t("Space ", "スペース "))
            .trimmingCharacters(in: .whitespaces)
    }

    /// The text between Spaces, and none for each Space.
    private var parts: [Substring?] {
        var parts: [Substring?] = []
        for (index, piece) in keys.split(separator: Self.space, omittingEmptySubsequences: false)
            .enumerated()
        {
            if index > 0 { parts.append(nil) }
            if !piece.isEmpty { parts.append(piece) }
        }
        return parts
    }
}

/// Columns as wide as their widest item, four rows deep, or as deep as it
/// takes for all of them to fit.
struct HintColumns: Layout {
    private static let gap: CGFloat = 40
    private static let widest: CGFloat = 280

    /// How wide each column is, and how many items stand under each other.
    static func columns(of items: [CGFloat], in width: CGFloat) -> (widths: [CGFloat], rows: Int) {
        var rows = min(4, max(1, items.count))
        while true {
            let widths = stride(from: 0, to: items.count, by: rows).map {
                items[$0..<min($0 + rows, items.count)].max() ?? 0
            }
            let gaps = CGFloat(max(0, widths.count - 1)) * gap
            if widths.count <= 1 || widths.reduce(gaps, +) <= width { return (widths, rows) }
            rows += 1
        }
    }

    private func sizes(_ subviews: Subviews) -> (widths: [CGFloat], height: CGFloat) {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        return (sizes.map { min(Self.widest, $0.width) }, sizes.map(\.height).max() ?? 0)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let items = sizes(subviews)
        let width = proposal.width ?? Self.widest
        let rows = Self.columns(of: items.widths, in: width).rows
        return CGSize(width: width, height: CGFloat(rows) * items.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let items = sizes(subviews)
        let (widths, rows) = Self.columns(of: items.widths, in: bounds.width)
        var x = bounds.minX
        for (column, width) in widths.enumerated() {
            for row in 0..<min(rows, subviews.count - column * rows) {
                subviews[column * rows + row].place(
                    at: CGPoint(x: x, y: bounds.minY + CGFloat(row) * items.height),
                    proposal: ProposedViewSize(width: width, height: items.height))
            }
            x += width + Self.gap
        }
    }
}
