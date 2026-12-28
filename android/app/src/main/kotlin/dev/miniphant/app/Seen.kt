package dev.miniphant.app

import android.os.SystemClock

/** How long a question has to be on show before it can be answered: less is no time to see that it is another one. */
const val PAUSE_MILLIS = 500L

/**
 * How long something that comes up or changes by itself has been on show as it
 * is and where it is, so that no tap on its way to something else answers it.
 */
class Seen(private val now: () -> Long = SystemClock::uptimeMillis) {
    private var what: Any? = null
    private var place: Any? = null
    private var since = 0L

    /** [what] is on show now; null for nothing. */
    fun shows(what: Any?) {
        if (what == this.what) return
        this.what = what
        since = now()
    }

    /** It is at [place] now; [scrolled] there by the user, it stays what they were looking at. True when it begins anew. */
    fun stands(place: Any, scrolled: Boolean = false): Boolean {
        val before = this.place
        this.place = place
        if (place == before || scrolled && before != null) return false
        since = now()
        return true
    }

    /** What is left until it may be answered, in milliseconds; null while it is not on show. */
    val left: Long? get() = if (what == null || place == null) null else (since + PAUSE_MILLIS - now()).coerceAtLeast(0)
}
