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
