/// The skills a bot may follow, as its switches show and change them: every
/// one the hub has, now and later (`nil`), or a chosen list of names.
public enum SkillChoice {
    /// The choice once the "All skills" switch is set: `nil` when on; when
    /// off, every skill the hub has, so nothing changes until one is
    /// switched off.
    public static func all(_ on: Bool, skills: [String]) -> [String]? {
        on ? nil : skills
    }

    /// Whether the switch of the skill `name` is on.
    public static func isOn(_ name: String, in allowed: [String]?) -> Bool {
        allowed?.contains(name) ?? true
    }

    /// The choice once the switch of the skill `name` is set; the others
    /// keep their order.
    public static func setting(_ name: String, on: Bool, in allowed: [String]?) -> [String] {
        var names = (allowed ?? []).filter { $0 != name }
        if on { names.append(name) }
        return names
    }

    /// The rows of a chosen list, the hub's skills in its order.
    public struct Rows: Equatable, Sendable {
        /// The hub's skills the bot may follow.
        public var chosen: [String]
        /// Names chosen that the hub has no skill of (any more), still shown
        /// so they can be switched off.
        public var missing: [String]
        /// The hub's skills the bot may not follow.
        public var others: [String]
    }

    public static func rows(allowed: [String], skills: [String]) -> Rows {
        Rows(
            chosen: skills.filter { allowed.contains($0) },
            missing: allowed.filter { !skills.contains($0) },
            others: skills.filter { !allowed.contains($0) })
    }
}
