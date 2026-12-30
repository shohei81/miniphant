package dev.miniphant.app

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.widget.RemoteViews
import androidx.annotation.StringRes
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.Joining
import uniffi.mphant_ffi.Notice
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus

/** What the user is looking at, so they are not notified about it as well. */
sealed interface Visible {
    /** The list of every session, where one that starts waiting or finishes shows. */
    data object Sessions : Visible

    data class Detail(val session: SessionKey) : Visible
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
    /** The user's own switch for it in the app, beside Android's. */
    val setting: (Habits) -> Setting<Boolean>?,
) {
    Waiting(
        "waiting",
        NotificationManagerCompat.IMPORTANCE_HIGH,
        R.string.notify_waiting,
        R.string.notify_waiting_hint,
        Habits::tellsWaiting,
    ),
    Finished(
        "finished",
        NotificationManagerCompat.IMPORTANCE_DEFAULT,
        R.string.notify_finished,
        R.string.notify_finished_hint,
        Habits::tellsFinished,
    ),
    Notices(
        "notices",
        NotificationManagerCompat.IMPORTANCE_HIGH,
        R.string.notify_notices,
        R.string.notify_notices_hint,
        Habits::tellsNotices,
    ),

    /** The ongoing notification that keeps the connections up; not something to be told about. */
    Connection(
        "connection",
        NotificationManagerCompat.IMPORTANCE_LOW,
        R.string.channel_connection,
        R.string.channel_connection_description,
        { null },
    ),
    ;

    companion object {
        /** What the user is told about, and can switch off one by one. */
        val told = listOf(Waiting, Finished, Notices)
    }
}

/** How many answers a notification has room for. */
private const val ANSWERS_SHOWN = 3

/**
 * The answers a notification offers: with more than fit, the one that allows
 * once, one that allows more and the refusal come first, so that both sides
 * can be taken.
 */
fun answersShown(question: Question): List<Choice> {
    val ordered = question.ordered
    if (ordered.size <= ANSWERS_SHOWN || question.kind != QuestionKind.APPROVAL) return ordered.take(ANSWERS_SHOWN)
    val kinds = ordered.distinctBy { it.kind }
    return (kinds + (ordered - kinds.toSet())).take(ANSWERS_SHOWN).sortedBy(ordered::indexOf)
}

/**
 * Whether the agent in a session has finished since it was as [before]. What had finished before the
 * app started is not news, nor is a command that ended in a shell. One that was cut off, as by a
 * restart of its machine, did not finish: another run of the agent is there now.
 */
fun hasFinished(before: Session?, now: Session): Boolean =
    now.status == SessionStatus.DONE && now.agent != null &&
        before != null && before.status != SessionStatus.DONE && before.run == now.run

/** Channels of earlier versions, for things the app no longer does. */
private val goneChannels = listOf("approvals", "replies", "routines", "calls")

/**
 * Posts the app's notifications: one per session that starts waiting for the
 * user, one per agent that finishes, and one per notice. Each goes away once
 * what it is about is answered, here or anywhere else, or is on screen.
 */
class Notifier(
    private val context: Context,
    private val hubs: HubRepository,
    private val habits: Habits,
    private val scope: CoroutineScope,
) {
    private val manager = NotificationManagerCompat.from(context)
    private var machines = emptyList<MachineState>()
    private var blocked = emptySet<SessionKey>()

    /** The sessions as they were at the last report. */
    private var known = emptyMap<SessionKey, Session>()
    private var visible: Visible? = null

    /** What the waiting sessions ask, as far as it was read. */
    private var asked = emptyMap<SessionKey, Asked>()

    /** The notifications that get their answers in a moment. */
    private val settling = HashMap<SessionKey, Job>()

    /** The machines that want to be let in. */
    private var asks = emptyList<Asks>()

    /** The devices this phone may join. */
    private var joining = emptyList<Joining>()

    // Notices do not replace each other, so each gets an id of its own;
    // starting from the clock keeps a restarted process from reusing the
    // ids of notices still on screen.
    private val noticeIds = AtomicInteger(SystemClock.elapsedRealtime().toInt())

    /** The notification of each notice a hub numbered, by machine and the hub's id. */
    private val notices = HashMap<Pair<String, ULong>, Int>()

    /** Notices seen somewhere, so that one arriving after the news is not shown. The hub repeats at most 64. */
    private val seenNotices = LinkedHashSet<Pair<String, ULong>>()

    private val switches = MutableStateFlow(0)

    /** Counts how often the user switched notifications or a kind of them on or off in Android's settings. */
    val switched: StateFlow<Int> = switches.asStateFlow()

    /** The user swiped the ongoing notification away: it stays away until they were in the app again. */
    val swiped = MutableStateFlow(false)

    /** The app is in front: what it notifies about now shows over it and counts as seen. */
    @Volatile
    var inFront = false

    init {
        nameChannels()
        for (channel in goneChannels) manager.deleteNotificationChannel(channel)
        scope.launch { habits.locks.flow.drop(1).collect { postAllAgain() } }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val receiver = object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) = switches.update { it + 1 }
            }
            val changes = IntentFilter(NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED)
            changes.addAction(NotificationManager.ACTION_NOTIFICATION_CHANNEL_BLOCK_STATE_CHANGED)
            ContextCompat.registerReceiver(context.applicationContext, receiver, changes, ContextCompat.RECEIVER_NOT_EXPORTED)
        }
    }

    /** Android's settings list them in the language they were last named in. */
    private fun nameChannels() {
        for (kind in NotificationKind.entries) {
            manager.createNotificationChannel(
                NotificationChannelCompat.Builder(kind.channel, kind.importance)
                    .setName(context.getString(kind.label))
                    .setDescription(context.getString(kind.description))
                    .setShowBadge(kind != NotificationKind.Connection)
                    .build(),
            )
        }
    }

    /** The app speaks another language from now on: what waits is said in it, too. */
    fun languageChanged() {
        nameChannels()
        postAllAgain()
    }

    /** Whether Android lets notifications of [kind] show: the app's are on, and so is that channel. */
    fun allowed(kind: NotificationKind): Boolean =
        manager.areNotificationsEnabled() &&
            manager.getNotificationChannelCompat(kind.channel)?.importance != NotificationManagerCompat.IMPORTANCE_NONE

    /** Android's own page for [kind], or for all notifications of the app. */
    fun settings(kind: NotificationKind?): Intent =
        if (kind == null) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        } else {
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, kind.channel)
        }

    /** Whether the user wants to be told about [kind] on [machineId]. */
    private fun wants(kind: NotificationKind, machineId: String): Boolean =
        kind.setting(habits)?.value != false && machineId !in habits.silentMachines.value

    /** Shows what a notification looks like. */
    fun test() {
        val notification = builder(NotificationKind.Notices)
            .setContentTitle(context.getString(R.string.notify_test_title))
            .setContentText(context.getString(R.string.notify_test_body))
            .setContentIntent(activity(Intent(context, MainActivity::class.java), requestCode = 0))
            .setAutoCancel(true)
            .build()
        show(TEST_TAG, 0, notification)
    }

    /** Leads back whoever had this version installed, which ended the app before their eyes. */
    fun updated() {
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName
        val notification = builder(NotificationKind.Notices)
            .setContentTitle(context.getString(R.string.updated_title, version))
            .setContentText(context.getString(R.string.updated_body))
            .setContentIntent(activity(Intent(context, MainActivity::class.java), requestCode = 0))
            .setAutoCancel(true)
            .build()
        show(UPDATED_TAG, 0, notification)
    }

    /**
     * Notifies about sessions that wait now and did not at the last call, and
     * agents that finished since, and withdraws the notifications of those no
     * longer waiting or finished.
     */
    @Synchronized
    fun machinesChanged(machines: List<MachineState>) {
        this.machines = machines
        val blockedNow = HashSet<SessionKey>()
        val knownNow = HashMap<SessionKey, Session>()
        for (machine in machines) {
            for (session in machine.sessions) {
                val key = SessionKey(machine.id, session.id)
                val before = known[key]
                knownNow[key] = session
                if (session.status == SessionStatus.BLOCKED) {
                    blockedNow += key
                    if (key !in blocked && !sees(key)) post(key, machine, session, problem = null)
                }
                if (hasFinished(before, session) && !sees(key)) finished(key, machine, session)
                // Looked at on another device, or started again.
                if (before?.status == SessionStatus.DONE && session.status != SessionStatus.DONE) manager.cancel(key.tag, FINISHED_ID)
            }
        }
        for (answered in blocked - blockedNow) {
            manager.cancel(answered.tag, WAITING_ID)
        }
        for (gone in known.keys - knownNow.keys) manager.cancel(gone.tag, FINISHED_ID)
        blocked = blockedNow
        // A machine that is not connected says nothing about its sessions;
        // what it last said stands, so its reconnecting is not a change.
        known = knownNow
    }

    /** Withdraws the notifications about what the user now has in front of them. */
    @Synchronized
    fun setVisible(visible: Visible?) {
        this.visible = visible
        for (key in known.keys) {
            if (sees(key)) {
                manager.cancel(key.tag, WAITING_ID)
                manager.cancel(key.tag, FINISHED_ID)
            }
        }
    }

    /** Says on the waiting session's notification why the answer given there did not reach it. */
    @Synchronized
    fun unanswered(key: SessionKey, problem: String) = postAgain(key, problem)

    /** Withdraws the waiting session's notification, whose answer arrived: what it asks next is news again. */
    @Synchronized
    fun answered(key: SessionKey) = manager.cancel(key.tag, WAITING_ID)

    /** What the waiting sessions ask was read, or is another question now: their notifications say it. */
    @Synchronized
    fun questionsChanged(asked: Map<SessionKey, Asked>) {
        val before = this.asked
        this.asked = asked
        for ((key, now) in asked) if (before[key] != now && !sees(key)) postAgain(key, problem = null)
    }

    /** Tells of machines that want to be let in, and withdraws what was answered or asks no more. With the app in front the card is on screen. */
    @Synchronized
    fun asksChanged(asks: List<Asks>) {
        for (gone in this.asks - asks.toSet()) manager.cancel(gone.tag, ASKS_ID)
        for (new in asks - this.asks.toSet()) {
            if (inFront || !wants(NotificationKind.Waiting, new.machineId)) continue
            val machine = machines.find { it.id == new.machineId }?.name.orEmpty()
            val where = context.getString(R.string.asks_where, machine)
            val number = grouped(new.wants.number)
            val notification = builder(NotificationKind.Waiting)
                .setContentTitle(context.getString(R.string.asks_title, new.wants.name))
                .setContentText("$number · $where")
                .setStyle(NotificationCompat.BigTextStyle().bigText("$where\n$number"))
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                // The answer needs a look at the number on the other screen: the card has the buttons.
                .setContentIntent(activity(Intent(context, MainActivity::class.java), requestCode = 0))
                .setAutoCancel(true)
                .build()
            show(new.tag, ASKS_ID, notification)
        }
        this.asks = asks
    }

    /** Tells that the user may join their devices with others, which the other side allows only after its code was read here. */
    @Synchronized
    fun joiningChanged(joining: List<Joining>) {
        for (gone in this.joining - joining.toSet()) manager.cancel(gone.tag, JOINING_ID)
        for (new in joining - this.joining.toSet()) {
            val machine = machines.find { it.hub == new.machineId }?.id.orEmpty()
            if (inFront || !wants(NotificationKind.Waiting, machine)) continue
            val notification = builder(NotificationKind.Waiting)
                .setContentTitle(context.getString(R.string.join_title, new.from))
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                .setContentIntent(activity(Intent(context, MainActivity::class.java), requestCode = 0))
                .setAutoCancel(true)
                .build()
            show(new.tag, JOINING_ID, notification)
        }
        this.joining = joining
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

    /** Shows what an agent or a device on [machineId] wants the user to see. Tapping it opens the session it is about. */
    @Synchronized
    fun notice(machineId: String, notice: Notice) {
        if (!wants(NotificationKind.Notices, machineId)) return
        val hidden = habits.hidesContent.value
        val key = machineId to notice.id
        if (key in seenNotices) return
        val machine = machines.find { it.id == machineId }
        val session = notice.session?.let { id -> machine?.sessions?.find { it.id == id } }
        val id = noticeIds.incrementAndGet()
        // One that stays is about other sessions, too.
        val about = session?.name?.takeUnless { notice.stays }
        val opens = (session?.let { sessionIntent(context, SessionKey(machineId, it.id)) } ?: Intent(context, MainActivity::class.java))
            .putExtra(NOTICE_MACHINE, machineId)
            .putExtra(NOTICE_ID, notice.id.toLong())
        val body = if (hidden) context.getString(R.string.notification_hidden) else notice.body
        val notification = builder(NotificationKind.Notices)
            .setContentTitle(if (hidden) context.getString(R.string.notify_notices) else notice.title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setSubText(listOfNotNull(about, machine?.name).joinToString(" · ").ifEmpty { null })
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(activity(opens, id))
            .setAutoCancel(true)
            .build()
        show(NOTICE_TAG, id, notification)
        notices[key] = id
        // It shows over the app the user has in front: they have seen it. One that stays is
        // there for the sessions it names, until those were looked at.
        if (inFront && !notice.stays) scope.launch { hubs.seenNotice(machineId, notice.id) }
    }

    /** The ongoing notification of [HubService]. */
    fun connection(standing: Standing): Notification {
        val resources = context.resources
        val (sessions, waiting, machines, connected) = standing
        val title =
            if (waiting > 0) {
                resources.getQuantityString(R.plurals.notification_waiting, waiting, waiting)
            } else {
                resources.getQuantityString(R.plurals.notification_watching, sessions, sessions)
            }
        val reached = resources.getQuantityString(R.plurals.notification_machines, machines, connected, machines)
        val hides = activity(settings(NotificationKind.Connection).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), requestCode = 0)
        return builder(NotificationKind.Connection)
            .setContentTitle(title)
            .setContentText(reached)
            .setStyle(NotificationCompat.BigTextStyle().bigText(reached + "\n" + context.getString(R.string.connection_hide_how)))
            .setContentIntent(activity(Intent(context, MainActivity::class.java), requestCode = 0))
            .addAction(NotificationCompat.Action.Builder(null, context.getString(R.string.connection_hide), hides).build())
            .setDeleteIntent(HubService.swiped(context))
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun builder(kind: NotificationKind): NotificationCompat.Builder =
        NotificationCompat.Builder(context, kind.channel)
            .setSmallIcon(R.drawable.ic_miniphant)
            // Android takes test_shop.py for an address, and puts "Open link" beside Yes and No.
            .setAllowSystemGeneratedContextualActions(false)

    private fun show(tag: String, id: Int, notification: Notification) {
        if (manager.areNotificationsEnabled()) manager.notify(tag, id, notification)
    }

    private fun sees(session: SessionKey): Boolean =
        when (val visible = visible) {
            Visible.Sessions -> true
            is Visible.Detail -> visible.session == session
            null -> false
        }

    /** Makes what waits anew: with the app locked it loses its answers, and gets them back afterwards. */
    @Synchronized
    private fun postAllAgain() {
        val standing = manager.activeNotifications.mapNotNullTo(HashSet()) { shown -> shown.tag.takeIf { shown.id == WAITING_ID } }
        for (key in blocked) if (key.tag in standing) postAgain(key, problem = null)
    }

    /** Gives the notification its answers, if it still stands there and says what it said. */
    @Synchronized
    private fun settled(key: SessionKey, question: Question, problem: String?) {
        if (asked[key]?.question != question || sees(key)) return
        if (manager.activeNotifications.any { it.id == WAITING_ID && it.tag == key.tag }) postAgain(key, problem, settled = true)
    }

    private fun postAgain(key: SessionKey, problem: String?, settled: Boolean = false) {
        if (key !in blocked) return
        val machine = machines.find { it.id == key.machineId } ?: return
        val session = machine.sessions.find { it.id == key.sessionId } ?: return
        post(key, machine, session, problem, settled)
    }

    /**
     * A waiting session, worded as its card is: what it asks as the title,
     * what it is about under it, and its answers as buttons, in the agent's
     * words. [problem] is why an answer given here did not arrive. The answers
     * come once it is [settled], so that no tap meant for what stood there
     * before gives one.
     */
    private fun post(key: SessionKey, machine: MachineState, session: Session, problem: String?, settled: Boolean = false) {
        settling.remove(key)?.cancel()
        if (!wants(NotificationKind.Waiting, key.machineId)) return
        val question = asked[key]?.question
        val hidden = habits.hidesContent.value
        val place = listOf(session.runs(context.resources), session.name, machine.name).joinToString(" · ")
        val said = question?.takeIf { !hidden }
        val text = if (hidden) {
            listOfNotNull(problem, context.getString(R.string.notification_hidden)).joinToString("\n")
        } else {
            listOfNotNull(problem, said?.body).joinToString("\n").ifEmpty { place }
        }
        val opens = activity(sessionIntent(context, key), key.hashCode())
        val room = NotificationRoom.of(context.resources)
        val waits = context.getString(R.string.notification_blocked_title, session.runs(context.resources))
        val title = said?.heading(context.resources) ?: waits
        // Folded, a notification has one line: the text is run together for it.
        val line = text.replace(Regex("\\s+"), " ")
        val whole = said == null || !said.cut && room.holds(title, text)
        val offer = context.getString(R.string.show_all_of_it)
        val builder = builder(NotificationKind.Waiting)
            .setContentTitle(if (whole) title else waits)
            .setContentText(if (said == null || whole && room.folds(line)) line else offer)
            .setStyle(NotificationCompat.BigTextStyle().bigText(if (whole) text else listOfNotNull(problem, offer).joinToString("\n")))
            .setSubText(place.takeIf { text != place })
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setContentIntent(opens)
            // Posted again once the question is read; that is not news.
            .setOnlyAlertOnce(problem == null || settled)
            .setAutoCancel(true)
        // A read-only phone can see what is asked but not answer it; with the
        // app locked, answers are given behind its lock.
        val answers = said?.takeIf { whole && machine.snapshot?.control == true && !habits.locks.value }?.let { question ->
            // As it comes in over other apps Android has the answers below the folded line, which is not all of the text then.
            if (!room.folds(line) && Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return@let emptyList()
            room.answers(question).map { (choice, label) -> answer(key, question, choice, label) }
        }
        if (settled) answers?.forEach { builder.addAction(it) }
        if (!answers.isNullOrEmpty() && !room.folds(line)) builder.setCustomHeadsUpContentView(comingIn(title, text))
        // Where what is asked or its answers have no room, all of it is offered in their place.
        if (!whole || answers?.isEmpty() == true) {
            builder.addAction(NotificationCompat.Action.Builder(null, context.getString(R.string.show_all), opens).build())
        }
        show(key.tag, WAITING_ID, builder.build())
        if (settled || question == null || answers.isNullOrEmpty()) return
        settling[key] = scope.launch {
            delay(PAUSE_MILLIS)
            settled(key, question, problem)
        }
    }

    /** A question as it comes in over other apps, without its answers. */
    private fun comingIn(title: String, text: String) = RemoteViews(context.packageName, R.layout.notification_question).apply {
        setTextViewText(R.id.title, title)
        setTextViewText(R.id.text, text)
    }

    /** The button that gives [choice] and says [label]; one that takes own words opens a field for them. */
    private fun answer(key: SessionKey, question: Question, choice: Choice, label: String): NotificationCompat.Action {
        val intent = AnswerReceiver.intent(context, key, question.seen, choice)
        val action = NotificationCompat.Action.Builder(null, label, broadcast(intent, filledIn = choice.writes))
            // An answer can let an agent run a command, so a locked phone asks who is holding it.
            .setAuthenticationRequired(true)
            // Nor does Android think up answers.
            .setAllowGeneratedReplies(false)
        if (choice.writes) {
            action.addRemoteInput(RemoteInput.Builder(AnswerReceiver.WORDS).setLabel(context.getString(R.string.own_answer_hint)).build())
        }
        return action.build()
    }

    private fun finished(key: SessionKey, machine: MachineState, session: Session) {
        if (!wants(NotificationKind.Finished, key.machineId)) return
        val notification = builder(NotificationKind.Finished)
            .setContentTitle(context.getString(R.string.notification_finished_title, session.runs(context.resources)))
            .setContentText(listOf(session.name, machine.name).joinToString(" · "))
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setContentIntent(activity(sessionIntent(context, key), key.hashCode()))
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
            .build()
        show(key.tag, FINISHED_ID, notification)
    }

    /** [filledIn] is for an intent the system adds the user's words to. */
    private fun broadcast(intent: Intent, filledIn: Boolean): PendingIntent {
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getBroadcast(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or if (filledIn) mutable else PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun activity(intent: Intent, requestCode: Int): PendingIntent =
        PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private val SessionKey.tag: String get() = "session/$machineId/$sessionId"

    private val Asks.tag: String get() = "asks/$machineId"

    private val Joining.tag: String get() = "joining/$number"

    private companion object {
        const val WAITING_ID = 1
        const val FINISHED_ID = 5
        const val ASKS_ID = 6
        const val JOINING_ID = 7
        const val TEST_TAG = "test"
        const val UPDATED_TAG = "updated"
        const val NOTICE_TAG = "notice"
        const val NOTICE_MACHINE = "notice-machine"
        const val NOTICE_ID = "notice-id"
        const val SEEN_NOTICES_KEPT = 256
    }
}
