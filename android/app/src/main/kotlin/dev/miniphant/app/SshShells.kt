package dev.miniphant.app

import androidx.compose.runtime.mutableStateMapOf
import dev.miniphant.app.terminal.Terminal
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.ScreenSize
import uniffi.mphant_ffi.SshException
import uniffi.mphant_ffi.TerminalColors

/** Which shell on a machine: where it is, and the [line] it was opened to run, if any. */
data class SshShell(val signIn: SshSignIn, val line: String? = null)

/**
 * The shells on machines over SSH, one for each address, and one for each
 * line that runs there. No hub keeps them, so the app does: one goes on while
 * its page is left, and is there again when the user comes back. Used on the
 * main thread alone.
 */
class SshShells(private val keys: SshKeys) {
    private val open = mutableStateMapOf<Pair<String, String?>, Terminal>()

    private val SshShell.place get() = signIn.address to line

    operator fun get(shell: SshShell): Terminal? = open[shell.place]

    /** Opens [shell], unless it runs. Its line ends it once it has worked, and leaves it to be read otherwise. */
    @Throws(SshException::class)
    suspend fun open(shell: SshShell, size: ScreenSize, colors: TerminalColors) {
        val before = get(shell)
        if (before != null && before.detached == null) return
        val auth = withContext(Dispatchers.Default) { keys.auth(shell.signIn) } ?: throw SshException.SignInRefused(emptyList())
        val opened = Terminal.overSsh(keys.target(shell.signIn), auth, size, colors)
        open.put(shell.place, opened)?.close()
        if (shell.line != null) {
            opened.type("${shell.line} && exit")
            opened.press("enter")
        }
    }

    /** Forgets [shell], which has ended. */
    fun close(shell: SshShell) {
        open.remove(shell.place)?.close()
    }
}
