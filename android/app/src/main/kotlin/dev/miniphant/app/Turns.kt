package dev.miniphant.app

import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole

/** What an agent did after the user [said] something, the newest step first; [said] is null for what came before the first message. */
data class Turn(val said: String?, val at: Long, val key: Long, val steps: List<ChatMessage>)

/** The turns of a conversation with the steps that [takes] lets through, the newest first; those without any are left out. */
fun turnsOf(messages: List<ChatMessage>, takes: (ChatMessage) -> Boolean): List<Turn> {
    val turns = ArrayList<Turn>()
    var said: ChatMessage? = null
    var steps = ArrayList<ChatMessage>()
    fun end() {
        val first = steps.firstOrNull() ?: return
        // A prompt with files begins with their paths; its last line is what was said.
        val line = said?.text?.trim()?.lines()?.let { lines -> lines.firstOrNull { !it.startsWith('/') } ?: lines.last() }
        turns += Turn(line, said?.at ?: first.at, (said ?: first).seq.toLong(), steps.asReversed())
        steps = ArrayList()
    }
    for (message in messages) {
        when (message.role) {
            ChatRole.USER -> {
                end()
                said = message
            }
            ChatRole.ACTION -> if (takes(message)) steps += message
            else -> {}
        }
    }
    end()
    return turns.asReversed()
}
