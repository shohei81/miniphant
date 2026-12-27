import Foundation
import MphantFFI
import SwiftUI
import UsageRules

/// What the foot of the sidebar says of one account's limits, or of a provider
/// that is paid by key. What counts and in which order, the client core says.
struct UsageRow: Identifiable, Equatable {
    struct Meter: Equatable {
        let label: String
        /// From 0 to 100.
        let left: Int
    }

    struct Money: Equatable {
        let text: String
        /// What is left of its limit, from 0 to 1.
        var left: Double?
    }

    let id: String
    /// The harness whose mark stands for it.
    let mark: String
    /// Whose it is, where that has to be told.
    var account: String?
    /// How old the numbers are, once that matters.
    var age: String?
    var meters: [Meter] = []
    var money: [Money] = []
    /// All there is to say about it.
    let says: String

    /// The windows with a place in a row: the shortest, and the one for a week.
    private static let most = 2

    /// `names` are those of the machines, by the ids they were given with.
    static func all(
        of usage: UsageOverview, names: [String: String], text: UsageText, now: Date
    ) -> [UsageRow] {
        let quotas = usage.quotas.map { UsageRow($0, names: names, text: text, now: now) }
        let spent = usage.spent.compactMap { UsageRow($0, names: names, text: text) }
        return quotas.filter { !$0.meters.isEmpty || !$0.money.isEmpty } + spent
    }

    private init(_ quota: Quota, names: [String: String], text: UsageText, now: Date) {
        func ago(_ at: UInt64) -> UInt64 { UInt64(max(0, now.timeIntervalSince1970 - Double(at))) }
        func name(_ window: QuotaWindow) -> String {
            text.window(minutes: window.minutes, models: window.models)
        }
        id = quota.id
        mark = quota.mark
        account = quota.account
        let age = ago(quota.asOf)
        self.age = age > UsageText.old ? text.ago(age) : nil
        // Those of single models only where nothing else is known.
        let common = quota.windows.filter { $0.models == nil }
        meters = (common.isEmpty ? quota.windows : common).prefix(Self.most).map {
            Meter(label: "\(name($0)) · \($0.leftPercent) %", left: Int($0.leftPercent))
        }
        money = quota.extra.compactMap { Money($0, text: text) }
        var says = [[quota.name, quota.plan].compactMap { $0 }.joined(separator: " ")]
        if let account { says.append(account) }
        says += quota.windows.map { window in
            text.left(
                of: name(window), percent: window.leftPercent,
                startsOver: window.resetsAt.map {
                    text.startsOver(Date(timeIntervalSince1970: TimeInterval($0)), now: now)
                })
        }
        says += money.map(\.text)
        if let reader = quota.seen.first {
            says.append(
                text.read(
                    text.ago(ago(reader.asOf)), by: reader.who(names, text),
                    also: quota.seen.dropFirst().map { $0.who(names, text) }))
        }
        self.says = says.joined(separator: "\n")
    }

    private init?(_ spent: Spent, names: [String: String], text: UsageText) {
        let sums = [spent.today, spent.month].map { text.sum(cost: $0.cost, tokens: $0.tokens) }
        guard let line = text.spent(spent.name, today: sums[0], month: sums[1]) else { return nil }
        id = "spent/\(spent.provider)"
        mark = spent.mark
        money = [Money(text: line)]
        var says = [line]
        if spent.month.cost != nil {
            says.append(text.estimate)
            if spent.month.unpriced > 0 { says.append(text.unpriced(spent.month.unpriced)) }
        }
        if !spent.seen.isEmpty {
            says.append(
                spent.seen.map { $0.who(names, text) }
                    .joined(separator: text.japanese ? "、" : ", "))
        }
        self.says = says.joined(separator: "\n")
    }
}

extension UsageRow.Money {
    /// What a provider reports beside its limits.
    fileprivate init?(_ extra: QuotaExtra, text words: UsageText) {
        switch extra.kind {
        case .extra:
            guard let used = extra.used else { return nil }
            text = words.extraUsage(used, of: extra.limit, unit: extra.unit)
        case .credits:
            guard let left = extra.left else { return nil }
            text = words.credits(left, unit: extra.unit)
        case .unknown: return nil
        }
        if let limit = extra.limit, limit > 0,
            let rest = extra.left ?? extra.used.map({ limit - $0 })
        {
            left = min(1, max(0, rest / limit))
        }
    }
}

extension UsageSeen {
    fileprivate func who(_ names: [String: String], _ text: UsageText) -> String {
        text.who(harness, on: names[machine])
    }
}

/// What is left of each account's limits on all machines together, and what is
/// paid by key.
struct UsageFooter: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang

    var body: some View {
        let asked =
            model.windowShown ? model.machines.filter { $0.state == .connected } : []
        UsageRows(rows: rows)
            .task(id: asked.map(\.id)) { await model.usage.watch(asked) }
    }

    /// With what machines that are away said last.
    private var rows: [UsageRow] {
        let answers = model.machines.compactMap(\.usageAnswer)
        // The minute began before what came since.
        let at = answers.map { Date(timeIntervalSince1970: TimeInterval($0.receivedAt)) }
        let now = at.reduce(model.now, max)
        return UsageRow.all(
            of: usageOverview(machines: answers, now: UInt64(now.timeIntervalSince1970)),
            names: Dictionary(
                uniqueKeysWithValues: model.machines.map { ($0.id.uuidString, $0.name) }),
            text: UsageText(japanese: lang == .ja), now: now)
    }
}

struct UsageRows: View {
    let rows: [UsageRow]
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(rows) { row in
                HStack(alignment: .top, spacing: Space.x8) {
                    AgentMark(icon: agentIcon(harness: row.mark), size: Size.smallIcon)
                        .padding(.top, 1)
                        .frame(width: Size.iconSlot)
                    VStack(alignment: .leading, spacing: Space.x6) {
                        if row.account != nil || row.age != nil { head(row) }
                        if !row.meters.isEmpty {
                            HStack(alignment: .top, spacing: Space.x8) {
                                ForEach(row.meters.indices, id: \.self) { index in
                                    let meter = row.meters[index]
                                    line(meter.label, left: Double(meter.left) / 100)
                                }
                            }
                        }
                        ForEach(row.money.indices, id: \.self) { index in
                            line(row.money[index].text, left: row.money[index].left)
                        }
                    }
                }
                .opacity(row.age == nil ? 1 : Strength.old)
                .contentShape(Rectangle())
                .help(row.says)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(row.says)
            }
        }
        .foregroundStyle(theme.tertiary)
        .padding(.horizontal, Space.x10)
    }

    private func head(_ row: UsageRow) -> some View {
        HStack(spacing: Space.x8) {
            Text(row.account ?? "")
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let age = row.age { Text(age).fixedSize() }
        }
        .text(.detail)
    }

    /// Words, over a bar where there is a limit.
    private func line(_ text: String, left: Double?) -> some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            Text(text)
                .text(.detail)
                .monospacedDigit()
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            if let left {
                GeometryReader { room in
                    Capsule().fill(theme.pressed).overlay(alignment: .leading) {
                        Capsule().fill(color(left)).frame(width: room.size.width * left)
                    }
                }
                .frame(height: 3)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func color(_ left: Double) -> Color {
        left <= 0.05 ? theme.danger : left <= 0.2 ? theme.attention : theme.secondary
    }
}
