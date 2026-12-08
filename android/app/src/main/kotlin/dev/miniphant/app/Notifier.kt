package dev.miniphant.app

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import java.util.concurrent.atomic.AtomicInteger
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** What the user is looking at, so they are not notified about it as well. */
sealed interface Visible {
    /** The session list, whose inbox shows every blocked session. */
    data object Inbox : Visible

    data class Detail(val session: SessionKey) : Visible
}

/**
 * Posts the app's notifications: one per session that starts waiting for the
 * user, and one per notice a bot sends.
 */
class Notifier(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)
    private var blocked = emptySet<SessionKey>()
    private var visible: Visible? = null

    // Notices do not replace each other, so each gets an id of its own;
    // starting from the clock keeps a restarted process from reusing the
    // ids of notices still on screen.
    private val noticeIds = AtomicInteger(SystemClock.elapsedRealtime().toInt())

    init {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL_CONNECTION, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(context.getString(R.string.channel_connection))
                .setDescription(context.getString(R.string.channel_connection_description))
                .setShowBadge(false)
                .build(),
        )
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL_WAITING, NotificationManagerCompat.IMPORTANCE_HIGH)
                .setName(context.getString(R.string.channel_waiting))
                .setDescription(context.getString(R.string.channel_waiting_description))
                .build(),
        )
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL_NOTICES, NotificationManagerCompat.IMPORTANCE_HIGH)
                .setName(context.getString(R.string.channel_notices))
                .setDescription(context.getString(R.string.channel_notices_description))
                .build(),
        )
    }

    /**
     * Notifies about sessions that are blocked now and were not at the last
     * call, and withdraws the notifications of those no longer blocked.
     */
    @Synchronized
    fun sessionsChanged(machines: List<MachineState>) {
        val now = HashSet<SessionKey>()
        for (machine in machines) {
            for (session in machine.sessions) {
                if (session.kind != SessionStatus.Blocked) continue
                val key = SessionKey(machine.id, session.id)
                now += key
                if (key !in blocked && !isVisible(key)) post(key, machine, session)
            }
        }
        for (answered in blocked - now) manager.cancel(answered.tag, WAITING_ID)
        blocked = now
    }

    @Synchronized
    fun setVisible(visible: Visible?) {
        this.visible = visible
        if (visible is Visible.Detail) manager.cancel(visible.session.tag, WAITING_ID)
    }

    /**
     * Shows what a bot on [machine] wants the user to see. Tapping it opens
     * the bot's session, if it has one.
     */
    fun notice(machine: MachineState?, notice: Notice) {
        if (!manager.areNotificationsEnabled()) return
        val bot = machine?.bots?.find { it.name == notice.bot }
        val session = bot?.session
        val intent =
            if (session != null) {
                MainActivity.sessionIntent(context, SessionKey(machine.id, session))
            } else {
                Intent(context, MainActivity::class.java)
            }
        val id = noticeIds.incrementAndGet()
        val notification = NotificationCompat.Builder(context, CHANNEL_NOTICES)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(notice.title)
            .setContentText(notice.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.body))
            .setSubText(bot?.title ?: notice.bot)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(intent, requestCode = id))
            .setAutoCancel(true)
            .build()
        manager.notify(NOTICE_TAG, id, notification)
    }

    /** The ongoing notification of [HubService]. */
    fun connection(machines: List<MachineState>): Notification {
        val resources = context.resources
        val waiting = machines.sumOf { machine -> machine.sessions.count { it.kind == SessionStatus.Blocked } }
        val sessions = machines.sumOf { it.sessions.size }
        val connected = machines.count { it.status is Status.Connected }
        val title =
            if (waiting > 0) {
                resources.getQuantityString(R.plurals.notification_waiting, waiting, waiting)
            } else {
                resources.getQuantityString(R.plurals.notification_watching, sessions, sessions)
            }
        return NotificationCompat.Builder(context, CHANNEL_CONNECTION)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(
                resources.getQuantityString(R.plurals.notification_machines, machines.size, connected, machines.size),
            )
            .setContentIntent(open(Intent(context, MainActivity::class.java), requestCode = 0))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun isVisible(key: SessionKey): Boolean =
        when (val visible = visible) {
            null -> false
            Visible.Inbox -> true
            is Visible.Detail -> visible.session == key
        }

    private fun post(key: SessionKey, machine: MachineState, session: Session) {
        if (!manager.areNotificationsEnabled()) return
        val notification = NotificationCompat.Builder(context, CHANNEL_WAITING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(
                context.getString(R.string.notification_blocked_title, machine.owner(session)?.title ?: session.agent),
            )
            .setContentText(listOfNotNull(session.title, session.workspace, machine.name).joinToString(" · "))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(MainActivity.sessionIntent(context, key), requestCode = key.hashCode()))
            .setAutoCancel(true)
            .build()
        manager.notify(key.tag, WAITING_ID, notification)
    }

    private fun open(intent: Intent, requestCode: Int): PendingIntent =
        PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private val SessionKey.tag: String get() = "$machineId/$sessionId"

    private companion object {
        const val CHANNEL_CONNECTION = "connection"
        const val CHANNEL_WAITING = "waiting"
        const val CHANNEL_NOTICES = "notices"
        const val WAITING_ID = 1
        const val NOTICE_TAG = "notice"
    }
}
