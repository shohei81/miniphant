import Foundation

/// The name a bot called `title` gets on the hub, as the hub allows bot
/// names: 1 to 32 of `a-z`, `0-9` and `-`, not starting with `-`. Letters
/// lose their accents and case; every run of anything else becomes one `-`.
/// `nil` when nothing of `title` is allowed, e.g. a title in Japanese: the
/// hub then names the bot after its role.
public func botName(for title: String) -> String? {
    let folded = title.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
    var name = ""
    for scalar in folded.unicodeScalars {
        if ("a"..."z").contains(scalar) || ("0"..."9").contains(scalar) {
            name.unicodeScalars.append(scalar)
        } else if !name.isEmpty, !name.hasSuffix("-") {
            name.append("-")
        }
    }
    name = String(name.prefix(32))
    while name.hasSuffix("-") { name.removeLast() }
    return name.isEmpty ? nil : name
}

/// The name the hub keeps for a bot this device asked to be called `sent`,
/// read from the hub's bot list: `sent` when the list has it, else the one
/// name listed `after` the bot was made that was not `before`, else `sent`.
/// The hub keeps names as sent; reading the list keeps what is said about
/// the bot, such as the hub's warning, on the bot the hub made.
public func madeBotName(sent: String, before: Set<String>, after: [String]) -> String {
    if after.contains(sent) { return sent }
    let new = after.filter { !before.contains($0) }
    return new.count == 1 ? new[0] : sent
}

/// Why a new bot cannot be called `title` on a machine whose bots have the
/// names `taken`, or `nil` when it can.
public func botNameProblem(_ title: String, taken: Set<String>) -> String? {
    let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
    if title.isEmpty { return "Give it a name." }
    if let name = botName(for: title), taken.contains(name) {
        return "A bot called “\(name)” is already there. Choose another name."
    }
    return nil
}
