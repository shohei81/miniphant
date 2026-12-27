import SwiftUI

/// A card for each account at a provider and for each provider paid by key,
/// whatever machines and agents use it.
struct UsageSection: View {
    let model: AppModel

    var body: some View {
        // Windows start over and numbers age while nothing is heard.
        TimelineView(.everyMinute) { context in
            let cards = model.usage(at: context.date)
            if !cards.isEmpty {
                CardSection(title: String(localized: "Usage")) {
                    VStack(spacing: Space.x12) {
                        ForEach(cards) { UsageCardView(card: $0) }
                    }
                }
                .padding(.top, Space.x8)
            }
        }
    }
}

struct UsageCardView: View {
    let card: UsageCard

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x14) {
            HStack(alignment: .top, spacing: Space.x12) {
                AgentMark(agent: card.mark).foregroundStyle(Theme.ink)
                let title = Text(verbatim: card.title).type(.contentStrong)
                    .foregroundStyle(Theme.ink)
                let whose = whose.map { Text(verbatim: $0).type(.caption) }
                if let plan = card.plan {
                    TitleAndValue {
                        title
                        Text(verbatim: plan).type(.detail)
                        whose
                    }
                } else {
                    VStack(alignment: .leading, spacing: TitleAndValue.spacing) {
                        title
                        whose
                    }
                }
            }
            ForEach(Array(card.lines.enumerated()), id: \.offset) { UsageLine(line: $1) }
            if !card.notes.isEmpty {
                VStack(alignment: .leading, spacing: Space.x4) {
                    ForEach(card.notes, id: \.self) { Text(verbatim: $0).type(.caption) }
                }
            }
        }
        .foregroundStyle(Theme.secondary)
        .opacity(card.age == nil ? 1 : 0.55)
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .panel(Theme.card)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: card.says))
    }

    /// The account, and how old the numbers are.
    private var whose: String? {
        let known = [card.account, card.age].compactMap { $0 }
        return known.isEmpty ? nil : known.joined(separator: " · ")
    }
}

/// A window or an amount, over a bar of what is left where there is a limit.
private struct UsageLine: View {
    let line: UsageCard.Line

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            HStack(spacing: Space.x8) {
                Text(verbatim: line.name).foregroundStyle(Theme.ink)
                Spacer(minLength: 0)
                if let value = line.value { Text(verbatim: value) }
            }
            .type(.control)
            .monospacedDigit()
            if let left = line.left {
                GeometryReader { room in
                    Capsule().fill(Theme.fillPressed).overlay(alignment: .leading) {
                        Capsule().fill(color(left)).frame(width: room.size.width * left)
                    }
                }
                .frame(height: 4)
            }
            if let note = line.note { Text(verbatim: note).type(.caption) }
        }
    }

    private func color(_ left: Double) -> Theme.Token {
        left <= 0.05 ? Theme.danger : left <= 0.2 ? Theme.attention : Theme.secondary
    }
}
