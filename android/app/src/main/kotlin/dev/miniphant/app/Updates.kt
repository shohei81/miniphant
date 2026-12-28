package dev.miniphant.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import androidx.annotation.StringRes
import androidx.core.content.IntentCompat
import java.io.FileNotFoundException
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Where the project's releases are. Nothing is installed from anywhere else, whatever a machine says. */
private const val RELEASES = "https://github.com/shohei81/miniphant/releases/download"

private const val CONNECT_MILLIS = 15_000
private const val READ_MILLIS = 30_000

/** How long a process started for an update waits for its machines to say what they have. */
private const val ANSWER_MILLIS = 30_000L

/** The version of a release, `1.2.3`. */
class Release private constructor(private val numbers: List<Int>) : Comparable<Release> {
    override fun compareTo(other: Release): Int =
        numbers.zip(other.numbers).firstNotNullOfOrNull { (a, b) -> a.compareTo(b).takeIf { it != 0 } } ?: 0

    override fun equals(other: Any?): Boolean = other is Release && numbers == other.numbers

    override fun hashCode(): Int = numbers.hashCode()

    override fun toString(): String = numbers.joinToString(".")

    /** Where its APK is, for this app and for a browser. */
    val file: String get() = "$RELEASES/v$this/Miniphant-$this.apk"

    companion object {
        private val written = Regex("""(\d{1,4})\.(\d{1,2})\.(\d{1,2})""")

        /** The release [text] names; null for a build that is none, such as `0.2.0-beta.1`. */
        fun of(text: String?): Release? =
            text?.let(written::matchEntire)?.destructured?.toList()?.map(String::toInt)?.let(::Release)
    }
}

/** The release this app should be: the newest its machines have, when that is newer than the [own] one. */
fun newer(own: Release?, machines: List<String?>): Release? {
    val newest = machines.mapNotNull(Release::of).maxOrNull() ?: return null
    return newest.takeIf { own != null && it > own }
}

/** How much of [size] bytes has [arrived], in percent; 0 while the server does not say how many there are. */
fun percent(arrived: Long, size: Long): Int = if (size > 0) (arrived * 100 / size).toInt() else 0

/** How far this app is on its way to the version its machines have. */
sealed interface Update {
    val release: Release

    /** It can be had. */
    data class There(override val release: Release) : Update

    /** [percent] of it has arrived. */
    data class Loading(override val release: Release, val percent: Int) : Update

    /** Android has it under the number [session], and ends this app to put the new one in its place. */
    data class Installing(override val release: Release, val session: Int) : Update

    /** It ended, or waits, without being installed. */
    data class Stopped(override val release: Release, val at: Stop) : Update
}

/** The step an update stopped at; [how] says what gets it on from there. */
enum class Stop(@param:StringRes val how: Int) {
    /** Miniphant may not install apps yet. */
    Permission(R.string.update_permission),

    /** GitHub does not have the file yet. */
    Missing(R.string.update_missing),
    BrokeOff(R.string.update_broke_off),

    /** Android asks before it installs, and has no yes yet: also when its question was left, of which it tells nothing. */
    Question(R.string.update_question),

    /** The same of Play Protect. */
    PlayProtect(R.string.update_play_protect),

    /** Android took the file and turned it down. */
    TurnedDown(R.string.update_refused),
}

/** Fetches a release and hands it to Android, and tells how far that is. */
fun interface Carrier {
    @Throws(IOException::class)
    suspend fun bring(release: Release, tell: (Update) -> Unit)
}

/**
 * Keeps the app at the version of its machines. A machine says which it has
 * as it connects; when that is newer, the same release is fetched from GitHub
 * and handed to Android, which takes it only when it is signed like this one.
 *
 * The user asks for it with a button, and [UpdateJob] while nobody uses the
 * phone. Android asks the user once whether Miniphant may install apps;
 * before Android 12 it asks about each update as well, so there none happens
 * by itself.
 */
class Updates(
    private val context: Context,
    private val habits: Habits,
    private val scope: CoroutineScope,
    private val log: ConnectionLog,
    private val own: Release? = Release.of(context.packageManager.getPackageInfo(context.packageName, 0).versionName),
    private val allows: () -> Boolean = context.packageManager::canRequestPackageInstalls,
    private val carrier: Carrier = Downloads(context),
) {
    private val now = MutableStateFlow<Update?>(null)

    /** The version this phone has. */
    val here: String get() = own.toString()

    /** Null while the app is as new as its machines. */
    val state: StateFlow<Update?> = now.asStateFlow()

    /** What Android has last: what it says of one before that is no news. */
    private var session: Int? = null

    /** Held while a release is fetched. */
    private val fetching = Mutex()

    /** Whether the user lets this app install others, and so itself. */
    val allowed: Boolean get() = allows()

    init {
        scope.launch { habits.updatesAlone.flow.drop(1).collect { on -> if (on && now.value != null) plan() } }
    }

    fun machinesChanged(machines: List<MachineState>) {
        val release = newer(own, machines.filter { it.connected }.map { it.snapshot?.version }) ?: return
        val known = now.value
        if (known != null && (known.release >= release || known is Update.Loading || known is Update.Installing)) return
        now.value = Update.There(release)
        // Android may end the app as the user allows it to install: what they asked for goes on.
        if (known == null && asked(release)) goOn(release)
        plan()
    }

    /** Has [UpdateJob] take it. Before Android 12 none comes without a question. */
    private fun plan() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) UpdateJob.schedule(context)
    }

    /** The user wants it now. While it is not [allowed], ask them for that and call this again. */
    fun install() {
        val release = now.value?.release ?: return
        habits.updateAsked.value = release.toString()
        goOn(release)
    }

    /** Goes on with what the user asked for, or says that they have to allow it first. */
    private fun goOn(release: Release) {
        if (!allowed) {
            now.value = Update.Stopped(release, Stop.Permission)
            return
        }
        scope.launch { take(release) }
        // Should it break off, it comes by itself later.
        plan()
    }

    /** The user is back from wherever they were, maybe from allowing it. */
    fun back() {
        val known = now.value ?: return
        if (known is Update.Stopped && known.at == Stop.Permission && allowed) goOn(known.release)
    }

    /** The user has the app in front, which Android was to end long ago: Play Protect waits for them, and tells nothing of it. */
    fun unanswered() {
        val known = now.value
        if (known is Update.Installing) now.value = Update.Stopped(known.release, Stop.PlayProtect)
    }

    private fun asked(release: Release) = habits.updateAsked.value == release.toString()

    /** Takes it while nobody uses the phone. Whether to come again for it. */
    suspend fun alone(): Boolean {
        val update = withTimeoutOrNull(ANSWER_MILLIS) { now.filterNotNull().first() } ?: return false
        if (update.release.toString() == habits.updateRefused.value) return false
        // It is planned again once the user changes that.
        if (!habits.updatesAlone.value || !allowed) return false
        if (update is Update.There || update is Update.Stopped) {
            // Whoever asked for it before they allowed it does not wait for it any more.
            habits.updateAsked.value = null
            take(update.release)
        }
        // What Android has now and may turn down is not fetched over and over.
        return now.value !is Update.Installing
    }

    private suspend fun take(release: Release) {
        if (!fetching.tryLock()) return
        now.value = Update.Loading(release, 0)
        // The one before is given up, and Android calls that a refusal.
        session = null
        try {
            carrier.bring(release) {
                if (it is Update.Installing) session = it.session
                now.value = it
            }
        } catch (e: CancellationException) {
            now.value = Update.There(release)
            throw e
        } catch (e: FileNotFoundException) {
            stopped(release, Stop.Missing, e)
        } catch (e: IOException) {
            stopped(release, Stop.BrokeOff, e)
        } catch (e: SecurityException) {
            // Whoever is using the phone may not install anything.
            stopped(release, Stop.TurnedDown, e)
        } finally {
            fetching.unlock()
        }
    }

    /**
     * What Android says of the installation [of]: its [status] as
     * [PackageInstaller] has them, a [message], and the [question] it wants
     * asked. After one that worked this app is gone, so it is something else.
     */
    fun answered(of: Int, status: Int, message: String?, question: Intent?) {
        val release = now.value?.release ?: return
        if (of != session) return
        when (status) {
            PackageInstaller.STATUS_SUCCESS -> Unit

            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                if (question != null && asked(release)) {
                    // Nothing is told when it is left, or cannot be shown as another app is in front.
                    now.value = Update.Stopped(release, Stop.Question)
                    // One that was left would only come back itself, and is over.
                    context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
                } else {
                    refused(release, Stop.Question, message)
                }
            }

            // Play Protect's no is a failed verification, and the user's to Android a rejected permission.
            PackageInstaller.STATUS_FAILURE_ABORTED ->
                refused(release, if ("VERIFICATION" in message.orEmpty()) Stop.PlayProtect else Stop.Question, message)

            else -> stopped(release, Stop.TurnedDown, message)
        }
    }

    /** It does not happen by itself any more, but can still be asked for. */
    private fun refused(release: Release, at: Stop, cause: Any?) {
        habits.updateRefused.value = release.toString()
        stopped(release, at, cause)
    }

    private fun stopped(release: Release, at: Stop, cause: Any?) {
        habits.updateAsked.value = null
        now.value = Update.Stopped(release, at)
        log.add(LOGGED_AS, "$release: $cause", failed = true)
    }
}

/** What the connection log calls this app. */
private const val LOGGED_AS = "Miniphant"

/** Takes releases from GitHub. */
private class Downloads(private val context: Context) : Carrier {
    private val installer by lazy { context.packageManager.packageInstaller }

    /** Hands the release to Android as it arrives. */
    override suspend fun bring(release: Release, tell: (Update) -> Unit) = withContext<Unit>(Dispatchers.IO) {
        // What one that was broken off left behind.
        for (old in installer.mySessions) installer.abandonSession(old.sessionId)
        val from = URL(release.file).openConnection() as HttpURLConnection
        from.connectTimeout = CONNECT_MILLIS
        from.readTimeout = READ_MILLIS
        try {
            from.inputStream.use { arriving ->
                val size = from.contentLengthLong
                val wanted = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                wanted.setAppPackageName(context.packageName)
                wanted.setSize(size)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    wanted.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                }
                val id = installer.createSession(wanted)
                installer.openSession(id).use { session ->
                    session.openWrite("app", 0, size).use { to ->
                        val piece = ByteArray(1 shl 16)
                        var arrived = 0L
                        while (true) {
                            val count = arriving.read(piece)
                            if (count < 0) break
                            ensureActive()
                            to.write(piece, 0, count)
                            arrived += count
                            tell(Update.Loading(release, percent(arrived, size)))
                        }
                        session.fsync(to)
                    }
                    tell(Update.Installing(release, id))
                    session.commit(answer(id).intentSender)
                }
            }
        } finally {
            // Also of an answer that was an error, whose text nobody reads.
            from.disconnect()
        }
    }

    /** Where Android says what became of the installation; it writes that into the intent. */
    private fun answer(id: Int): PendingIntent {
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        val intent = Intent(context, InstallReceiver::class.java)
        return PendingIntent.getBroadcast(context, id, intent, PendingIntent.FLAG_UPDATE_CURRENT or mutable)
    }
}

/** Hears from Android what became of an update. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = (context.applicationContext as MiniphantApp).updates.answered(
        intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, PackageInstaller.SessionInfo.INVALID_ID),
        intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE),
        intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE),
        IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java),
    )
}

/** The first thing a new version does: it goes on with what the old one did, and leads back whoever asked for it. */
class ReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val app = context.applicationContext as MiniphantApp
        if (app.habits.updateAsked.value != null) {
            app.habits.updateAsked.value = null
            app.notifier.updated()
        }
        if (app.hubs.machines.value.any { it.active }) {
            HubService.startIfAllowed(app)
            CatchUpJob.schedule(app)
        } else {
            // The old version may have left it scheduled.
            CatchUpJob.cancel(app)
        }
    }
}
