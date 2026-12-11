package dev.miniphant.app

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.annotation.StringRes
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import dev.miniphant.app.call.CallState
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.mphant_ffi.Approval
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** What the user is looking at, so they are not notified about it as well. */
sealed interface Visible {
    /** The list of every session, where one that starts waiting or finishes shows. */
    data object Sessions : Visible

    /** The list of everything that waits: sessions and approvals. */
    data object Inbox : Visible

    data class Detail(val session: SessionKey) : Visible

    /** A bot's conversation, with its replies and its pending approvals. */
    data class Chat(val bot: BotKey) : Visible
}

/**
 * The kinds of notification, each in a channel of its own so that Android's
 * settings can switch each off. The order is the one Settings lists them in.
 */
enum class NotificationKind(
    val channel: String,
    val importance: Int,
    @param:StringRes val label: Int,
    @param:StringRes val description: Int,
) {
    Approvals(
        "approvals",
        NotificationManagerCompat.IMPORTANCE_HIGH,
        R.string.channel_approvals,
        R.string.channel_approvals_description,
    ),
    Waiting(
        "waiting",
        NotificationManagerCompat.IMPORTANCE_HIGH,
        R.string.channel_waiting,
        R.string.channel_waiting_description,
    ),
    Finished(
        "finished",
        NotificationManagerCompat.IMPORTANCE_DEFAULT,
        R.string.channel_finished,
        R.string.channel_finished_description,
    ),
    Replies(
        "replies",
        NotificationManagerCompat.IMPORTANCE_DEFAULT,
        R.string.channel_replies,
        R.string.channel_replies_description,
    ),
    Routines(
        "routines",
        NotificationManagerCompat.IMPORTANCE_DEFAULT,
        R.string.channel_routines,
        R.string.channel_routines_description,
    ),
    Notices(
        "notices",
        NotificationManagerCompat.IMPORTANCE_HIGH,
        R.string.channel_notices,
        R.string.channel_notices_description,
    ),

    /** The ongoing notification that keeps the connections up; not something to be told about. */
    Connection(
        "connection",
        NotificationManagerCompat.IMPORTANCE_LOW,
        R.string.channel_connection,
        R.string.channel_connection_description,
    ),

    /** Low, so that the call's own notification makes no sound over the call. */
    Calls(
        "calls",
        NotificationManagerCompat.IMPORTANCE_LOW,
        R.string.channel_calls,
        R.string.channel_calls_description,
    ),
    ;

    companion object {
        /** What the user is told about, and can switch off one by one. */
        val told = listOf(Approvals, Waiting, Finished, Replies, Routines, Notices)
    }
}

/** How much of a bot's reply a notification carries. */
private const val REPLY_PREVIEW_CHARS = 300

/** How much of a waiting session's terminal is read for its notification, and how much of that is shown. */
private const val QUESTION_LINES = 12u
private const val QUESTION_SHOWN = 6

/** How long the notification about a waiting session waits for its terminal before it goes without. */
private const val QUESTION_MILLIS = 5_000L

/**
 * The answers a waiting session's notification offers: the numbered choices
 * agents ask with, which its terminal, shown above them, names.
 */
private val answers = listOf("1", "2", "3")

/**
 * Posts the app's notifications: one per approval and per session that
 * starts waiting for the user, one per session that finishes, one per reply
 * or routine result of a bot nobody is looking at, and one per notice. Each
 * goes away once what it is about is answered, here or anywhere else, or is
 * on screen.
 */
class Notifier(
    private val context: Context,
    private val hubs: HubRepository,
    private val scope: CoroutineScope,
) {
    private val manager = NotificationManagerCompat.from(context)
    private var machines = emptyList<MachineState>()
    private var blocked = emptySet<SessionKey>()
    private var asked = emptySet<ApprovalKey>()

    /**
     * How each session stood at the last report. A session counts as having
     * finished only when it was seen doing something else before: what had
     * finished before the app started is not news.
     */
    private var statuses = emptyMap<SessionKey, SessionStatus>()
    private var visible: Visible? = null

    /** The end of each waiting session's terminal, read when it started waiting: usually its question. */
    private val questions = HashMap<SessionKey, String>()

    // Notices do not replace each other, so each gets an id of its own;
    // starting from the clock keeps a restarted process from reusing the
    // ids of notices still on screen.
    private val noticeIds = AtomicInteger(SystemClock.elapsedRealtime().toInt())

    /** The message each bot's reply or routine notification shows, by its tag and id. */
    private val replies = HashMap<Pair<String, Int>, ULong>()

    /** How far each bot's conversation was seen, here or on another device. */
    private val seenUpTo = HashMap<BotKey, ULong>()

    /** The notification of each notice a hub numbered, by machine and the hub's id. */
    private val notices = HashMap<Pair<String, ULong>, Int>()

    /** Notices seen somewhere, so that one arriving after the news is not shown. The hub repeats at most 64. */
    private val seenNotices = LinkedHashSet<Pair<String, ULong>>()

    /** The app is in front: what it notifies about now shows over it and counts as seen. */
    @Volatile
    var inFront = false

    init {
        for (kind in NotificationKind.entries) {
            manager.createNotificationChannel(
                NotificationChannelCompat.Builder(kind.channel, kind.importance)
                    .setName(context.getString(kind.label))
                    .setDescription(context.getString(kind.description))
                    .setShowBadge(kind != NotificationKind.Connection && kind != NotificationKind.Calls)
                    .build(),
            )
        }
    }

    /** Whether notifications of [kind] can show: the app's are on, and so is that channel. */
    fun shows(kind: NotificationKind): Boolean =
        manager.areNotificationsEnabled() &&
            manager.getNotificationChannelCompat(kind.channel)?.importance != NotificationManagerCompat.IMPORTANCE_NONE

    /**
     * Notifies about sessions and approvals that wait now and did not at the
     * last call, and sessions that finished since, and withdraws the
     * notifications of those no longer waiting or finished.
     */
    @Synchronized
    fun machinesChanged(machines: List<MachineState>) {
        this.machines = machines
        val blockedNow = HashSet<SessionKey>()
        val askedNow = HashSet<ApprovalKey>()
        val statusesNow = HashMap<SessionKey, SessionStatus>()
        for (machine in machines) {
            for (session in machine.sessions) {
                val key = SessionKey(machine.id, session.id)
                val now = session.kind
                val before = statuses[key]
                statusesNow[key] = now
                when (now) {
                    SessionStatus.Blocked -> {
                        blockedNow += key
                        if (key !in blocked && !sees(key)) {
                            post(key, machine, session, problem = null)
                            readQuestion(key)
                        }
                    }

                    SessionStatus.Done -> if (before != null && before != now && !sees(key)) finished(key, machine, session)

                    else -> {}
                }
                // Looked at in herdr, or started again.
                if (before == SessionStatus.Done && now != before) manager.cancel(key.tag, FINISHED_ID)
            }
            for (approval in machine.approvals) {
                val key = ApprovalKey(machine.id, approval.id)
                askedNow += key
                if (key !in asked && !sees(machine, approval)) post(key, machine, approval, problem = null)
            }
        }
        for (answered in blocked - blockedNow) {
            manager.cancel(answered.tag, WAITING_ID)
            questions -= answered
        }
        for (gone in statuses.keys - statusesNow.keys) manager.cancel(gone.tag, FINISHED_ID)
        for (decided in asked - askedNow) manager.cancel(decided.tag, APPROVAL_ID)
        blocked = blockedNow
        asked = askedNow
        // A machine that is not connected says nothing about its sessions;
        // what it last said stands, so its reconnecting is not a change.
        statuses = statusesNow
    }

    /** Withdraws the notifications about what the user now has in front of them. */
    @Synchronized
    fun setVisible(visible: Visible?) {
        this.visible = visible
        for (machine in machines) {
            for (session in machine.sessions) {
                val key = SessionKey(machine.id, session.id)
                if (sees(key)) {
                    manager.cancel(key.tag, WAITING_ID)
                    manager.cancel(key.tag, FINISHED_ID)
                }
            }
            for (approval in machine.approvals) {
                if (sees(machine, approval)) manager.cancel(ApprovalKey(machine.id, approval.id).tag, APPROVAL_ID)
            }
        }
        if (visible is Visible.Chat) {
            manager.cancel(visible.bot.tag, REPLY_ID)
            manager.cancel(visible.bot.tag, ROUTINE_ID)
        }
    }

    /** Says on the approval's notification why the answer given there did not reach the hub. */
    @Synchronized
    fun undecided(key: ApprovalKey, problem: String) {
        val machine = machines.find { it.id == key.machineId } ?: return
        val approval = machine.approvals.find { it.id == key.id } ?: return
        post(key, machine, approval, problem)
    }

    /** Says on the waiting session's notification why the answer given there did not reach it. */
    @Synchronized
    fun unanswered(key: SessionKey, problem: String) {
        val machine = machines.find { it.id == key.machineId } ?: return
        val session = machine.sessions.find { it.id == key.sessionId } ?: return
        if (key in blocked) post(key, machine, session, problem)
    }

    /**
     * Shows the end of [bot]'s answer to the message numbered [seq], unless
     * its chat is on screen: as a routine's result when a routine asked.
     * Tapping it opens the chat.
     */
    @Synchronized
    fun answered(bot: BotKey, seq: ULong, conversation: List<ChatMessage>) {
        if (!manager.areNotificationsEnabled()) return
        if (visible == Visible.Chat(bot)) return
        val reply = conversation.lastOrNull { it.role == ChatRole.BOT || it.role == ChatRole.PROBLEM } ?: return
        // Read on another device before the news got here.
        seenUpTo[bot]?.let { if (reply.seq <= it) return }
        val text = (if (reply.role == ChatRole.BOT) Markdown.plain(reply.text) else reply.text).take(REPLY_PREVIEW_CHARS)
        val routine = conversation.find { it.seq == seq }?.takeIf { it.role == ChatRole.ROUTINE }
        val kind = if (routine != null) NotificationKind.Routines else NotificationKind.Replies
        val notification = builder(kind)
            .setContentTitle(title(bot))
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSubText(routine?.let { context.getString(R.string.notification_routine, it.text) })
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(Destination.Chat(bot), bot.hashCode()))
            .setAutoCancel(true)
            .build()
        val id = if (routine != null) ROUTINE_ID else REPLY_ID
        replies[bot.tag to id] = reply.seq
        manager.notify(bot.tag, id, notification)
    }

    /** [bot]'s conversation was seen down to [seq] somewhere: its replies and routine results up to there are old news. */
    @Synchronized
    fun chatSeen(bot: BotKey, seq: ULong) {
        // The hub says it only when it grows, or anew after a conversation started over.
        seenUpTo[bot] = seq
        for (id in listOf(REPLY_ID, ROUTINE_ID)) {
            val shown = replies[bot.tag to id] ?: continue
            if (shown <= seq) {
                manager.cancel(bot.tag, id)
                replies -= bot.tag to id
            }
        }
    }

    /** These notices from [machineId] were seen on some device. */
    @Synchronized
    fun noticesSeen(machineId: String, seen: List<ULong>) {
        for (notice in seen) {
            val key = machineId to notice
            seenNotices += key
            notices.remove(key)?.let { manager.cancel(NOTICE_TAG, it) }
        }
        while (seenNotices.size > SEEN_NOTICES_KEPT) seenNotices.remove(seenNotices.first())
    }

    /** A notice's notification was tapped: tell its machine, so the others withdraw theirs. */
    fun opened(intent: Intent) {
        val machineId = intent.getStringExtra(NOTICE_MACHINE) ?: return
        val notice = intent.getLongExtra(NOTICE_ID, 0L).toULong()
        scope.launch { hubs.seenNotice(machineId, notice) }
    }

    /** Shows what a bot or device on [machineId] wants the user to see. Tapping it opens the bot's chat. */
    @Synchronized
    fun notice(machineId: String, notice: Notice) {
        if (!manager.areNotificationsEnabled()) return
        val bot = notice.bot?.let { BotKey(machineId, it) }
        val key = machineId to notice.id
        if (notice.id != 0uL && key in seenNotices) return
        val id = noticeIds.incrementAndGet()
        val opens = (if (bot != null) Destination.Chat(bot).intent(context) else Intent(context, MainActivity::class.java))
            .putExtra(NOTICE_MACHINE, machineId)
            .putExtra(NOTICE_ID, notice.id.toLong())
        val notification = builder(NotificationKind.Notices)
            .setContentTitle(notice.title)
            .setContentText(notice.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.body))
            .setSubText(bot?.let(::title))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(activity(opens, id))
            .setAutoCancel(true)
            .build()
        manager.notify(NOTICE_TAG, id, notification)
        if (notice.id != 0uL) notices[key] = id
        // It shows over the app the user has in front: they have seen it.
        if (inFront) scope.launch { hubs.seenNotice(machineId, notice.id) }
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
        return builder(NotificationKind.Connection)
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
        return NotificationCompat.Builder(context, NotificationKind.Calls.channel)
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

    private fun builder(kind: NotificationKind): NotificationCompat.Builder =
        NotificationCompat.Builder(context, kind.channel).setSmallIcon(R.drawable.ic_notification)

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

    /**
     * Reads what the waiting session's terminal ends with, which is what it
     * asks, and shows it on its notification. The notification is up
     * already; it is not held back for this.
     */
    private fun readQuestion(key: SessionKey) {
        scope.launch {
            val text = withTimeoutOrNull(QUESTION_MILLIS) {
                try {
                    hubs.read(key, QUESTION_LINES)
                } catch (_: HubException) {
                    null
                }
            } ?: return@launch
            val question = text.lines().filter { it.isNotBlank() }.takeLast(QUESTION_SHOWN).joinToString("\n")
            if (question.isNotEmpty()) asked(key, question)
        }
    }

    @Synchronized
    private fun asked(key: SessionKey, question: String) {
        if (key !in blocked || sees(key)) return
        val machine = machines.find { it.id == key.machineId } ?: return
        val session = machine.sessions.find { it.id == key.sessionId } ?: return
        questions[key] = question
        post(key, machine, session, problem = null)
    }

    /**
     * A waiting session can be answered from its notification with the keys
     * that answer most questions; what it asks is shown when it could be
     * read. [problem] is why an answer given there did not arrive.
     */
    private fun post(key: SessionKey, machine: MachineState, session: Session, problem: String?) {
        if (!manager.areNotificationsEnabled()) return
        val place = listOfNotNull(session.title, session.workspace, machine.name).joinToString(" · ")
        val text = problem ?: questions[key] ?: place
        val builder = builder(NotificationKind.Waiting)
            .setContentTitle(context.getString(R.string.notification_blocked_title, session.agent))
            .setContentText(text.replace(Regex("\\s+"), " "))
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSubText(place.takeIf { text != place })
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(open(Destination.Session(key), key.hashCode()))
            // Posted again once the question is read; that is not news.
            .setOnlyAlertOnce(problem == null)
            .setAutoCancel(true)
        // A read-only phone can see what is asked but not answer it.
        if (machine.snapshot?.control == true) {
            for (answer in answers) builder.addAction(answer(key, answer))
        }
        manager.notify(key.tag, WAITING_ID, builder.build())
    }

    private fun finished(key: SessionKey, machine: MachineState, session: Session) {
        if (!manager.areNotificationsEnabled()) return
        val notification = builder(NotificationKind.Finished)
            .setContentTitle(context.getString(R.string.notification_finished_title, session.agent))
            .setContentText(listOfNotNull(session.title, session.workspace, machine.name).joinToString(" · "))
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setContentIntent(open(Destination.Session(key), key.hashCode()))
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
            .build()
        manager.notify(key.tag, FINISHED_ID, notification)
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
        val builder = builder(NotificationKind.Approvals)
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
        val label = context.getString(if (allow) R.string.allow else R.string.deny)
        return NotificationCompat.Action.Builder(null, label, broadcast(AnswerReceiver.decision(context, key, allow)))
            // Allowing lets a bot act for the user, so a locked phone asks
            // who is holding it first. Anyone may say no.
            .setAuthenticationRequired(allow)
            .build()
    }

    /** Answering an agent's question can let it run a command, so a locked phone asks who is holding it. */
    private fun answer(key: SessionKey, answer: String): NotificationCompat.Action =
        NotificationCompat.Action.Builder(null, answer, broadcast(AnswerReceiver.keys(context, key, answer)))
            .setAuthenticationRequired(true)
            .build()

    private fun broadcast(intent: Intent): PendingIntent =
        PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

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
        const val WAITING_ID = 1
        const val APPROVAL_ID = 3
        const val REPLY_ID = 4
        const val FINISHED_ID = 5
        const val ROUTINE_ID = 6
        const val NOTICE_TAG = "notice"
        const val NOTICE_MACHINE = "notice-machine"
        const val NOTICE_ID = "notice-id"
        const val SEEN_NOTICES_KEPT = 256
    }
}
