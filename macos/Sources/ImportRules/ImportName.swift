/// The bot name an archive's import asks the hub for. Replacing deletes the
/// bot with that name, so it is exactly the bot the confirmation named,
/// whatever was typed before the user chose to replace; otherwise it is the
/// typed name, or none for the name in the archive.
public func importName(typed: String?, replacing confirmed: String?) -> String? {
    confirmed ?? typed
}
