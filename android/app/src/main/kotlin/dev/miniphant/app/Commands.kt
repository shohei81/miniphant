package dev.miniphant.app

import uniffi.mphant_ffi.AgentCommand

/**
 * The commands that [text], beginning with `/`, may be about: those whose
 * name begins with it, then those that have it somewhere in the name, then
 * those that have its letters in order, then those whose detail has it, each
 * as the agent lists them.
 */
fun commandsFor(text: String, commands: List<AgentCommand>): List<AgentCommand> {
    val wanted = text.removePrefix("/")
    if (wanted.isEmpty()) return commands
    return commands
        .mapNotNull { command ->
            val rank = when {
                command.name.startsWith(text, ignoreCase = true) -> 0
                command.name.contains(wanted, ignoreCase = true) -> 1
                hasInOrder(command.name, wanted) -> 2
                command.detail.contains(wanted, ignoreCase = true) -> 3
                else -> return@mapNotNull null
            }
            rank to command
        }
        .sortedBy { it.first }
        .map { it.second }
}
