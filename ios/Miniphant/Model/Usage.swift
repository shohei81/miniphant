import Foundation
import MphantFFI
import UsageRules

/// What the machines page says of one account's limits, or of a provider that
/// is paid by key. What counts and in which order, the client core says.
struct UsageCard: Identifiable, Equatable {
    struct Line: Equatable {
        let name: String
        var value: String?
        var note: String?
        /// From 0 to 1, where there is a limit.
        var left: Double?
        /// All of it, to be read out.
        let says: String
    }

    let id: String
    /// The harness whose mark stands for it.
    let mark: String
    let title: String
    var plan: String?
    /// Whose it is, where that has to be told.
    var account: String?
    /// How old the numbers are, once that matters.
    var age: String?
    var lines: [Line] = []
    /// Who read it, and what there is to know about it.
    var notes: [String] = []

    var says: String {
        let title = [title, plan].compactMap { $0 }.joined(separator: " ")
        return ([title, account].compactMap { $0 } + lines.map(\.says) + notes)
            .joined(separator: "\n")
    }

    /// `names` are those of the machines, by the ids they were given with.
    static func all(
        of usage: UsageOverview, names: [String: String], text: UsageText, now: Date
    ) -> [UsageCard] {
        let quotas = usage.quotas.map { UsageCard($0, names: names, text: text, now: now) }
        let spent = usage.spent.compactMap { UsageCard($0, names: names, text: text) }
        return quotas.filter { !$0.lines.isEmpty } + spent
    }

    private init(_ quota: Quota, names: [String: String], text: UsageText, now: Date) {
        func age(_ at: UInt64) -> UInt64 { UInt64(max(0, now.timeIntervalSince1970 - Double(at))) }
        id = quota.id
        mark = quota.mark
        title = quota.name
        plan = quota.plan
        account = quota.account
        let old = age(quota.asOf)
        self.age = old > UsageText.old ? text.ago(old) : nil
        lines =
            quota.windows.map { window in
                let name = text.window(minutes: window.minutes, models: window.models)
                let startsOver = window.resetsAt.map {
                    text.startsOver(Date(timeIntervalSince1970: TimeInterval($0)), now: now)
                }
                return Line(
                    name: name, value: text.left(window.leftPercent), note: startsOver,
                    left: Double(min(window.leftPercent, 100)) / 100,
                    says: text.left(of: name, percent: window.leftPercent, startsOver: startsOver))
            } + quota.extra.compactMap { Line($0, text: text) }
        if let reader = quota.seen.first {
            notes = [
                text.read(
                    text.ago(age(reader.asOf)), by: reader.who(names, text),
                    also: quota.seen.dropFirst().map { $0.who(names, text) })
            ]
        }
    }

    private init?(_ spent: Spent, names: [String: String], text: UsageText) {
        let sums = [spent.today, spent.month].map { text.sum(cost: $0.cost, tokens: $0.tokens) }
        guard let said = text.spent(spent.name, today: sums[0], month: sums[1]) else { return nil }
        id = "spent/\(spent.provider)"
        mark = spent.mark
        title = said
        if spent.month.cost != nil {
            notes.append(text.estimate)
            if spent.month.unpriced > 0 { notes.append(text.unpriced(spent.month.unpriced)) }
        }
        if !spent.seen.isEmpty {
            notes.append(
                spent.seen.map { $0.who(names, text) }
                    .joined(separator: text.japanese ? "、" : ", "))
        }
    }
}

extension UsageCard.Line {
    /// What a provider reports beside its limits.
    fileprivate init?(_ extra: QuotaExtra, text: UsageText) {
        switch extra.kind {
        case .extra:
            guard let used = extra.used else { return nil }
            name = text.extraUsage(used, of: extra.limit, unit: extra.unit)
        case .credits:
            guard let left = extra.left else { return nil }
            name = text.credits(left, unit: extra.unit)
        case .unknown: return nil
        }
        says = name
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

extension AppModel {
    /// What is left of each account's limits on all machines together, and what
    /// is paid by key, with what machines that are away said last.
    func usage(at now: Date) -> [UsageCard] {
        let answers = shown.compactMap(\.usageAnswer)
        // An answer may have come after the minute began.
        let now = answers.map { Date(timeIntervalSince1970: TimeInterval($0.receivedAt)) }
            .reduce(now, max)
        return UsageCard.all(
            of: usageOverview(machines: answers, now: UInt64(now.timeIntervalSince1970)),
            names: Dictionary(
                uniqueKeysWithValues: shown.map { ($0.id.uuidString, name(of: $0)) }),
            text: UsageText(japanese: speaksJapanese), now: now)
    }
}
