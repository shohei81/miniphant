/// Whether what the hub warned about the bot named `bot` on the machine
/// `owner` still stands once `machine` lists its bots, named `listed`. It
/// stands while its bot is listed: a removed bot takes its warning with it,
/// so a bot made again under the same name never shows the old one. Another
/// machine's list says nothing about it.
public func botWarningStands<Machine: Equatable>(
    bot: String, on owner: Machine, after listed: some Sequence<String>, of machine: Machine
) -> Bool {
    owner != machine || listed.contains(bot)
}

/// What the hub warned about each bot, keyed by its machine and name, so a
/// warning about one bot never replaces another's.
public struct BotWarnings<Machine: Hashable>: Equatable {
    private struct Key: Hashable {
        let machine: Machine
        let bot: String
    }

    private var texts: [Key: String] = [:]

    public init() {}

    /// The warning standing for the bot named `bot` on `machine`, if any.
    public subscript(bot bot: String, on machine: Machine) -> String? {
        texts[Key(machine: machine, bot: bot)]
    }

    /// Records the outcome of making or changing a bot: its new warning, or
    /// none, which clears the one it had.
    public mutating func record(_ warning: String?, bot: String, on machine: Machine) {
        texts[Key(machine: machine, bot: bot)] = warning
    }

    /// Drops the warning of a bot that was removed or dismissed.
    public mutating func clear(bot: String, on machine: Machine) {
        texts[Key(machine: machine, bot: bot)] = nil
    }

    /// Keeps only the warnings that still stand once `machine` lists `listed`.
    public mutating func prune(after listed: some Sequence<String>, of machine: Machine) {
        let names = Set(listed)
        texts = texts.filter {
            botWarningStands(bot: $0.key.bot, on: $0.key.machine, after: names, of: machine)
        }
    }
}
