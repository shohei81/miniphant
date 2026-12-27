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

    /** Android has it, and ends this app to put the new one in its place. */
    data class Installing(override val release: Release) : Update

    data class Failed(override val release: Release, @param:StringRes val why: Int) : Update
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
) {
    private val installer by lazy { context.packageManager.packageInstaller }
    private val now = MutableStateFlow<Update?>(null)

    /** Null while the app is as new as its machines. */
    val state: StateFlow<Update?> = now.asStateFlow()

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
        if (known == null && asked(release) && allowed) scope.launch { take(release) }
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
        if (!allowed) return
        scope.launch { take(release) }
        // Should it break off, it comes by itself later.
        plan()
    }

    private fun asked(release: Release) = habits.updateAsked.value == release.toString()

    /** Takes it while nobody uses the phone. Whether to come again for it. */
    suspend fun alone(): Boolean {
        val update = withTimeoutOrNull(ANSWER_MILLIS) { now.filterNotNull().first() } ?: return false
        if (update.release.toString() == habits.updateRefused.value) return false
        // It is planned again once the user changes that.
        if (!habits.updatesAlone.value || !allowed) return false
        if (update is Update.There || update is Update.Failed) {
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
        try {
            fetch(release)
        } catch (e: CancellationException) {
            now.value = Update.There(release)
            throw e
        } catch (e: FileNotFoundException) {
            failed(release, R.string.update_missing, e)
        } catch (e: IOException) {
            failed(release, R.string.update_broke_off, e)
        } catch (e: SecurityException) {
            // Whoever is using the phone may not install anything.
            failed(release, R.string.update_refused, e)
        } finally {
            fetching.unlock()
        }
    }

    /** Hands the release to Android as it arrives. */
    private suspend fun fetch(release: Release) = withContext(Dispatchers.IO) {
        // What one that was broken off left behind.
        for (old in installer.mySessions) installer.abandonSession(old.sessionId)
        val from = URL("$RELEASES/v$release/Miniphant-$release.apk").openConnection() as HttpURLConnection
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
                            now.value = Update.Loading(release, percent(arrived, size))
                        }
                        session.fsync(to)
                    }
                    now.value = Update.Installing(release)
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

    /** After an installation that worked this app is gone, so what arrives here is something else. */
    fun answered(said: Intent) {
        val release = now.value?.release ?: return
        when (said.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> Unit

            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val question = IntentCompat.getParcelableExtra(said, Intent.EXTRA_INTENT, Intent::class.java)
                if (question != null && asked(release)) {
                    // Until they agree, everything is as it was.
                    now.value = Update.There(release)
                    context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                } else {
                    refused(release)
                }
            }

            PackageInstaller.STATUS_FAILURE_ABORTED -> refused(release)

            else -> failed(release, R.string.update_refused, said.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE))
        }
    }

    /** It does not happen by itself any more, but can still be asked for. */
    private fun refused(release: Release) {
        habits.updateAsked.value = null
        habits.updateRefused.value = release.toString()
        now.value = Update.There(release)
    }

    private fun failed(release: Release, @StringRes why: Int, cause: Any?) {
        habits.updateAsked.value = null
        now.value = Update.Failed(release, why)
        log.add(context.getString(R.string.app_name), "$release: $cause", failed = true)
    }
}

/** Hears from Android what became of an update. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = (context.applicationContext as MiniphantApp).updates.answered(intent)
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
