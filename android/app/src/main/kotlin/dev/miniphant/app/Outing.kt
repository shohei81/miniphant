package dev.miniphant.app

/**
 * Tells a way out of the app that leads back to it, such as to the camera,
 * from leaving it: it leads back when the other app answered, and soon.
 */
class Outing(private val now: () -> Long) {
    private var stepsOut = false
    private var answered = false
    private var since: Long? = null

    /** The user is with an app that was asked for something. */
    val away: Boolean get() = since != null

    /** The app opens another app that comes back to it with something. */
    fun stepOut() {
        stepsOut = true
    }

    /** The app is not on screen any more. Whether it was left for good. */
    fun left(): Boolean {
        since = if (stepsOut) now() else null
        stepsOut = false
        answered = false
        return !away
    }

    /** The other app answered, if only that nothing was chosen. */
    fun answered() {
        stepsOut = false
        answered = true
    }

    /** The app is in front again. Whether it was left all the same: from the other app one can go anywhere. */
    fun back(): Boolean {
        val began = since ?: return false
        since = null
        return !answered || now() - began > LONGEST_MILLIS
    }

    /** Whoever holds the phone has just shown who they are. */
    fun forget() {
        stepsOut = false
        since = null
    }

    private companion object {
        const val LONGEST_MILLIS = 60_000L
    }
}
