package dev.miniphant.app

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import dev.miniphant.app.call.CallState
import java.util.concurrent.atomic.AtomicInteger
import uniffi.mphant_ffi.Approval
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** What the user is looking at, so they are not notified about it as well. */
sealed interface Visible {
    /** The list of every session, where one that starts waiting shows. */
    data object Sessions : Visible

    /** The list of everything that waits: sessions and approvals. */
    data object Inbox : Visible

    data class Detail(val session: SessionKey) : Visible

    /** A bot's conversation, with its replies and its pending approvals. */
    data class Chat(val bot: BotKey) : Visible
}

/** How much of a bot's reply a notification carries. */
private const val REPLY_PREVIEW_CHARS = 300

/**
 * Posts the app's notifications: one per session or approval that starts
 * waiting for the user, one per reply of a bot nobody is looking at, and
 * one per notice.
 */
class Notifier(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)
    private var machines = emptyList<MachineState>()
    private var blocked = emptySet<SessionKey>()
    private var asked = emptySet<ApprovalKey>()
    private var visible: Visible? = null

    // Notices do not replace each other, so each gets an id of its own;
    // starting from the clock keeps a restarted process from reusing the
    // ids of notices still on screen.
    private val noticeIds = AtomicInteger(SystemClock.elapsedRealtime().toInt())

    init {
        val low = NotificationManagerCompat.IMPORTANCE_LOW
        val normal = NotificationManagerCompat.IMPORTANCE_DEFAULT
        val high = NotificationManagerCompat.IMPORTANCE_HIGH
        channel(CHANNEL_CONNECTION, low, R.string.channel_connection, R.string.channel_connection_description)
        channel(CHANNEL_WAITING, high, R.string.channel_waiting, R.string.channel_waiting_description)
        channel(CHANNEL_APPROVALS, high, R.string.channel_approvals, R.string.channel_approvals_description)
        channel(CHANNEL_REPLIES, normal, R.string.channel_replies, R.string.channel_replies_description)
        channel(CHANNEL_NOTICES, high, R.string.channel_notices, R.string.channel_notices_description)
        // Low, so that the call's own notification makes no sound over the call.
        channel(CHANNEL_CALLS, low, R.string.channel_calls, R.string.channel_calls_description)
    }

    /**
     * Notifies about sessions and approvals that wait now and did not at the
     * last call, and withdraws the notifications of those no longer waiting.
     */
    @Synchronized
    fun machinesChanged(machines: List<MachineState>) {
        this.machines = machines
        val blockedNow = HashSet<SessionKey>()
        val askedNow = HashSet<ApprovalKey>()
        for (machine in machines) {
            for (session in machine.blocked) {
                val key = SessionKey(machine.id, session.id)
                blockedNow += key
                if (key !in blocked && !sees(key)) post(key, machine, session)
            }
            for (approval in machine.approvals) {
                val key = ApprovalKey(machine.id, approval.id)
                askedNow += key
                if (key !in asked && !sees(machine, approval)) post(key, machine, approval, problem = null)
            }
        }
        for (answered in blocked - blockedNow) manager.cancel(answered.tag, WAITING_ID)
        for (decided in asked - askedNow) manager.cancel(decided.tag, APPROVAL_ID)
        blocked = blockedNow
        asked = askedNow
    }

    /** Withdraws the notifications about what the user now has in front of them. */
    @Synchronized
    fun setVisible(visible: Visible?) {
        this.visible = visible
        for (machine in machines) {
            for (session in machine.blocked) {
                val key = SessionKey(machine.id, session.id)
                if (sees(key)) manager.cancel(key.tag, WAITING_ID)
            }
            for (approval in machine.approvals) {
                if (sees(machine, approval)) manager.cancel(ApprovalKey(machine.id, approval.id).tag, APPROVAL_ID)
            }
        }
        if (visible is Visible.Chat) manager.cancel(visible.bot.tag, REPLY_ID)
    }

    /** Says on the approval's notification why the answer given there did not reach the hub. */
    @Synchronized
    fun undecided(key: ApprovalKey, problem: String) {
        val machine = machines.find { it.id == key.machineId } ?: return
        val approval = machine.approvals.find { it.id == key.id } ?: return
        post(key, machine, approval, problem)
    }

    /**
     * Shows the end of [bot]'s answer, unless its chat is on screen. Tapping
     * it opens the chat.
     */
    @Synchronized
    fun answered(bot: BotKey, conversation: List<ChatMessage>) {
        if (!manager.areNotificationsEnabled()) return
        if (visible == Visible.Chat(bot)) return
        val reply = conversation.lastOrNull { it.role == ChatRole.BOT || it.role == ChatRole.PROBLEM } ?: return
        val text = if (reply.role == ChatRole.BOT) Markdown.plain(reply.text) else reply.text
        val notification = NotificationCompat.Builder(context, CHANNEL_REPLIES)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title(bot))
            .setContentText(text.take(REPLY_PREVIEW_CHARS))
            .setStyle(NotificationCompat.BigTextStyle().bigText(text.take(REPLY_PREVIEW_CHARS)))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(Destination.Chat(bot), bot.hashCode()))
            .setAutoCancel(true)
            .build()
        manager.notify(bot.tag, REPLY_ID, notification)
    }

    /** Shows what a bot or device on [machineId] wants the user to see. Tapping it opens the bot's chat. */
    @Synchronized
    fun notice(machineId: String, notice: Notice) {
        if (!manager.areNotificationsEnabled()) return
        val bot = notice.bot?.let { BotKey(machineId, it) }
        val id = noticeIds.incrementAndGet()
        val notification = NotificationCompat.Builder(context, CHANNEL_NOTICES)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(notice.title)
            .setContentText(notice.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.body))
            .setSubText(bot?.let(::title))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(
                if (bot != null) open(Destination.Chat(bot), id) else launch(id),
            )
            .setAutoCancel(true)
            .build()
        manager.notify(NOTICE_TAG, id, notification)
    }

    /** The ongoing notification of [HubService]. */
    fun connection(machines: List<MachineState>): Notification {
        val resources = context.resources
        val waiting = machines.waiting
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
            .setContentIntent(launch(requestCode = 0))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    /**
     * What takes the place of [connection] while a call runs: who it is
     * with, how it stands, and [end] to hang up without opening the app.
     */
    fun call(call: CallState, end: PendingIntent): Notification {
        val bot = Person.Builder().setName(title(call.bot)).setImportant(true).build()
        return NotificationCompat.Builder(context, CHANNEL_CALLS)
            .setSmallIcon(R.drawable.ic_call)
            .setStyle(NotificationCompat.CallStyle.forOngoingCall(bot, end))
            .setContentText(context.getString(call.phase.label))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setContentIntent(open(Destination.Call(call.bot), call.bot.hashCode()))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun channel(id: String, importance: Int, name: Int, description: Int) {
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(id, importance)
                .setName(context.getString(name))
                .setDescription(context.getString(description))
                .setShowBadge(id != CHANNEL_CONNECTION)
                .build(),
        )
    }

    private fun sees(session: SessionKey): Boolean =
        when (val visible = visible) {
            Visible.Sessions, Visible.Inbox -> true
            is Visible.Detail -> visible.session == session
            else -> false
        }

    private fun sees(machine: MachineState, approval: Approval): Boolean =
        when (val visible = visible) {
            Visible.Inbox -> true
            is Visible.Chat -> visible.bot == approval.bot?.let { BotKey(machine.id, it) }
            else -> false
        }

    /** The bot's title while it is known, its name otherwise. */
    private fun title(bot: BotKey): String =
        machines.find { it.id == bot.machineId }?.bots?.find { it.name == bot.name }?.title ?: bot.name

    private fun post(key: SessionKey, machine: MachineState, session: Session) {
        if (!manager.areNotificationsEnabled()) return
        val notification = NotificationCompat.Builder(context, CHANNEL_WAITING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(context.getString(R.string.notification_blocked_title, session.agent))
            .setContentText(listOfNotNull(session.title, session.workspace, machine.name).joinToString(" · "))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(Destination.Session(key), key.hashCode()))
            .setAutoCancel(true)
            .build()
        manager.notify(key.tag, WAITING_ID, notification)
    }

    /**
     * An approval can be answered from its notification. [problem] is why an
     * answer given there did not go through, when one did not.
     */
    private fun post(key: ApprovalKey, machine: MachineState, approval: Approval, problem: String?) {
        if (!manager.areNotificationsEnabled()) return
        val asker = approval.bot?.let { title(BotKey(machine.id, it)) }
            ?: context.getString(R.string.approval_from_device)
        val text = problem ?: approval.detail
        val builder = NotificationCompat.Builder(context, CHANNEL_APPROVALS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(approval.title)
            // Folded, a notification has one line: the detail, often laid-out JSON, is run together for it.
            .setContentText(text.replace(Regex("\\s+"), " "))
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSubText("$asker · ${machine.name}")
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(Destination.Inbox, key.hashCode()))
            .setOnlyAlertOnce(problem == null)
        // A read-only phone can see what is asked but not answer it.
        if (machine.snapshot?.control == true) {
            builder.addAction(decision(key, allow = false)).addAction(decision(key, allow = true))
        }
        manager.notify(key.tag, APPROVAL_ID, builder.build())
    }

    private fun decision(key: ApprovalKey, allow: Boolean): NotificationCompat.Action {
        val intent = PendingIntent.getBroadcast(
            context,
            0,
            ApprovalReceiver.intent(context, key, allow),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val label = context.getString(if (allow) R.string.allow else R.string.deny)
        return NotificationCompat.Action.Builder(null, label, intent)
            // Allowing lets a bot act for the user, so a locked phone asks
            // who is holding it first. Anyone may say no.
            .setAuthenticationRequired(allow)
            .build()
    }

    private fun open(destination: Destination, requestCode: Int): PendingIntent =
        activity(destination.intent(context), requestCode)

    private fun launch(requestCode: Int): PendingIntent =
        activity(Intent(context, MainActivity::class.java), requestCode)

    private fun activity(intent: Intent, requestCode: Int): PendingIntent =
        PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private val SessionKey.tag: String get() = "session/$machineId/$sessionId"
    private val ApprovalKey.tag: String get() = "approval/$machineId/$id"
    private val BotKey.tag: String get() = "reply/$machineId/$name"

    private companion object {
        const val CHANNEL_CONNECTION = "connection"
        const val CHANNEL_WAITING = "waiting"
        const val CHANNEL_APPROVALS = "approvals"
        const val CHANNEL_REPLIES = "replies"
        const val CHANNEL_NOTICES = "notices"
        const val CHANNEL_CALLS = "calls"
        const val WAITING_ID = 1
        const val APPROVAL_ID = 3
        const val REPLY_ID = 4
        const val NOTICE_TAG = "notice"
    }
}
