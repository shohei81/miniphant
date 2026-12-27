package dev.miniphant.app.terminal

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.miniphant.app.HubRepository
import dev.miniphant.app.SessionKey
import java.util.concurrent.atomic.AtomicBoolean
import uniffi.mphant_ffi.LiveScreen
import uniffi.mphant_ffi.LiveScreenListener
import uniffi.mphant_ffi.ScreenCursor
import uniffi.mphant_ffi.ScreenRun
import uniffi.mphant_ffi.ScreenSize
import uniffi.mphant_ffi.SshAuth
import uniffi.mphant_ffi.SshException
import uniffi.mphant_ffi.SshTarget
import uniffi.mphant_ffi.TerminalColors
import uniffi.mphant_ffi.TerminalState
import uniffi.mphant_ffi.sshTerminal
import uniffi.mphant_ffi.unseenSize

/**
 * A terminal while a screen shows it: a session's, or a shell's on a machine
 * reached over SSH. Lives on the main thread; the client core keeps what it
 * shows, and attaches a session's again after a reconnect.
 */
@Stable
class Terminal private constructor(/** Whether the hub says what stands in it; over SSH there is none. */ val hubKnows: Boolean) : LiveScreenListener {
    private val main = Handler(Looper.getMainLooper())
    private val pending = AtomicBoolean()
    private val watchers = LinkedHashSet<() -> Unit>()
    private var live: LiveScreen? = null

    /** Counts what changed; rows read at one count stay right until the next. */
    var revision by mutableIntStateOf(0)
        private set

    /** The size it has, who reads what is typed, and where an agent takes input; null until it is attached. */
    var state by mutableStateOf<TerminalState?>(null)
        private set

    /** Why it is not shown any more; empty when its session just ended. Null while it is shown. */
    var detached by mutableStateOf<String?>(null)
        private set

    /** The size asked for: this phone's, or null for the one it has. */
    private var asked: ScreenSize? = null

    val sticky = StickyKeys()

    /** A session's, shown at the size it has until a view that fits it says otherwise. */
    constructor(hubs: HubRepository, session: SessionKey, colors: TerminalColors) : this(hubKnows = true) {
        live = hubs.liveScreen(session, null, colors, this)
    }

    /** Called on the client core's threads, at most every 33 ms. */
    override fun changed() {
        if (pending.compareAndSet(false, true)) main.post(::refresh)
    }

    override fun detached(reason: String?) {
        main.post { if (live != null) detached = reason.orEmpty() }
    }

    private fun refresh() {
        pending.set(false)
        val screen = live ?: return
        revision++
        state = screen.state()
        // A session is attached again after a break; a shell over SSH only has some output left.
        if (hubKnows) detached = null
        for (watcher in watchers) watcher()
    }

    fun watch(watcher: () -> Unit) {
        watchers += watcher
    }

    fun unwatch(watcher: () -> Unit) {
        watchers -= watcher
    }

    /** The lines [first] until [first] + [count], counted from the oldest kept. */
    fun rows(first: Int, count: Int): List<List<ScreenRun>> =
        live?.rows(first.toUInt(), count.toUInt()).orEmpty().map { it.runs }

    /** How many lines there are: those scrolled away and those on screen. */
    val total: Int get() = live?.total()?.toInt() ?: 0

    val cursor: ScreenCursor? get() = live?.cursor()

    /** Presses [key] with the modifiers held in the key row, which are then let go. */
    fun press(key: String, ctrl: Boolean = false, alt: Boolean = false, shift: Boolean = false) {
        live?.press(key, ctrl || sticky.ctrl, alt || sticky.alt, shift)
        sticky.release()
    }

    /** Types [text]; a single character counts as a key while Ctrl or Alt is held. */
    fun type(text: String) {
        if (text.isEmpty()) return
        if (sticky.held && text.codePointCount(0, text.length) == 1) press(text) else live?.text(text)
    }

    fun paste(text: String) {
        if (text.isNotEmpty()) live?.paste(text)
    }

    /** Hands a program that scrolls by itself [lines] of scrolling, up when negative; false when the app's own scrollback is to move. */
    fun scroll(lines: Int): Boolean = live?.scroll(lines) == true

    /** Gives the terminal the size of this phone's view, taking it back from another device; null leaves it the one it has. */
    fun fit(size: ScreenSize?) {
        if (size == asked && (size == null || state?.let { it.cols == size.cols && it.rows == size.rows } == true)) return
        asked = size
        live?.fit(size)
    }

    /** Whether this phone gave it a size, which another device may have taken over since. */
    val fitted: Boolean get() = asked != null

    /** Nobody sees it behind its conversation: it keeps the size it has, unless the hub could not read the agent's screen in that. */
    fun unseen() {
        val has = state?.let { ScreenSize(it.cols, it.rows) } ?: return
        val size = unseenSize(has)
        if (size != has) fit(size)
    }

    /** What is on screen now, as text. */
    fun shown(): String {
        val rows = state?.rows?.toInt() ?: return ""
        return rows(maxOf(0, total - rows), rows).joinToString("\n") { line -> line.joinToString("") { it.text }.trimEnd() }.trim('\n')
    }

    companion object {
        /** A shell on [target], signed in with [auth]. It ends with its connection. */
        @Throws(SshException::class)
        suspend fun overSsh(target: SshTarget, auth: SshAuth, size: ScreenSize, colors: TerminalColors): Terminal {
            val terminal = Terminal(hubKnows = false)
            terminal.asked = size
            terminal.live = sshTerminal(target, auth, size, colors, terminal)
            terminal.changed()
            return terminal
        }
    }

    fun close() {
        live?.destroy()
        live = null
        watchers.clear()
    }
}
