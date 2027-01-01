package dev.miniphant.app

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.PromptListener
import uniffi.mphant_ffi.Unsent
import uniffi.mphant_ffi.WaitingPrompt

/** The largest file a hub takes, as the protocol has it. */
private const val MAX_BYTES = 32 * 1024 * 1024

private const val PREVIEW_PX = 384

/** How long what is typed may wait to be on the disk. */
private const val KEEP_MILLIS = 1_000L

/** A file of this phone on its way to a machine, for an agent to read there. The app has a copy of it, under its [id], until it was sent. */
@Stable
class Attachment(val id: String, name: String, there: String? = null) {
    sealed interface State {
        data object Sending : State

        /** Where it is on the machine. */
        data class There(val path: String) : State

        /** The machine did not take it; trying again may help. */
        data object Failed : State
    }

    var name by mutableStateOf(name)
        internal set
    var state by mutableStateOf(there?.let(State::There) ?: State.Sending)
    var preview by mutableStateOf<Bitmap?>(null)

    /** In bytes, once it was read. */
    var size by mutableStateOf<Long?>(null)
    internal var job: Job? = null
}

/** What was sent to a session, until its conversation has it. */
data class Outgoing(
    val key: ULong,
    /** As the agent gets it. */
    val prompt: String,
    /** The user's own words of it, and the files that went with them. */
    val text: String = prompt,
    val files: List<Attachment> = emptyList(),
    /** The number of the user's last message before it, -1 without one. Null when nothing will tell that the conversation has it. */
    val after: Long? = null,
    /** The client core has told of it. */
    val told: Boolean = false,
    /** It went out, so the agent may have it. */
    val sent: Boolean = false,
)

/** An [Attachment] as it is kept: [there] is where it is on its machine, once it is. */
data class KeptFile(val id: String, val name: String, val there: String?)

/** What is kept of a draft over the end of the app: the text and the files, whether it [cameBack], and why if the user was not told yet. */
data class Kept(val text: String, val why: Unsent? = null, val cameBack: Boolean = why != null, val files: List<KeptFile> = emptyList()) {
    val empty: Boolean get() = text.isBlank() && files.isEmpty()
}

/** What the user is about to send to one session, and what they sent that the hub has not answered yet. */
@Stable
class Draft(kept: Kept = Kept("")) {
    var text by mutableStateOf(kept.text)
    val attachments = mutableStateListOf<Attachment>().apply { addAll(kept.files.map { Attachment(it.id, it.name, it.there) }) }

    /** What was sent and the hub has not answered yet, in order. */
    var waiting by mutableStateOf(emptyList<Outgoing>())
        private set

    /** What the agent has, and the conversation may not show yet: that takes a moment, and longer while the agent works. */
    var landing by mutableStateOf(emptyList<Outgoing>())
        private set

    /** Why something came back from there, until the user was told. */
    var returned by mutableStateOf(kept.why)

    /** What is written was sent, and came back by itself: it is not to be lost with its session. */
    private var cameBack = kept.cameBack

    /** Every attached file is on the machine. */
    val complete: Boolean get() = attachments.all { it.state is Attachment.State.There }

    val empty: Boolean get() = text.isBlank() && attachments.isEmpty()

    /** It can go to another session once its own has ended. */
    val homeless: Boolean get() = cameBack && !empty

    /** What goes to the agent. */
    val prompt: String
        get() = promptOf(attachments.mapNotNull { (it.state as? Attachment.State.There)?.path }, text)

    /** Writes an agent's [command] into the composer, for the user to send; false when something is there already. */
    fun begin(command: String): Boolean {
        if (!empty) return false
        text = command
        return true
    }

    /** It was sent as [key], after the user's message [after] of the conversation. */
    fun sent(key: ULong, after: Long?) {
        // An agent's command and a command of the shell are no messages.
        val lands = !text.startsWith('/') && !text.startsWith('!')
        waiting += Outgoing(key, prompt, text.trim(), attachments.toList(), after.takeIf { lands })
        text = ""
        attachments.clear()
        cameBack = false
    }

    /** These are all that have no answer now. */
    fun heard(prompts: List<WaitingPrompt>) {
        val before = waiting
        val gone = before.filter { one -> prompts.none { it.key == one.key } }
        waiting = prompts.map { known(it).copy(told = true, sent = it.sent) } + gone.filter { !it.told }
        landing += gone.filter { it.sent && it.after != null }
    }

    /** These are not sent any more. */
    fun returned(prompts: List<WaitingPrompt>, why: Unsent) {
        cameBack = true
        giveBack(prompts.map(::known), why)
    }

    /** Puts [prompts] above what is written, and says [why] if it was not the user who took them back. */
    fun giveBack(prompts: List<Outgoing>, why: Unsent?) {
        waiting = waiting.filter { one -> prompts.none { it.key == one.key } }
        text = joined(prompts.map { it.text } + text)
        attachments.addAll(0, prompts.flatMap { it.files })
        returned = why ?: returned
    }

    /** Nothing sends what waits any more. Of what went out nobody will know whether it arrived. */
    fun giveUp() {
        cameBack = cameBack || waiting.isNotEmpty()
        giveBack(waiting, if (waiting.any { it.sent }) Unsent.Unknown else null)
    }

    /** Puts [words], which were written for another session, above what is written. */
    fun takeOver(words: String) {
        text = joined(listOf(words, text))
    }

    /** What the draft is when the app starts again now. */
    fun kept() = Kept(
        joined(waiting.map { it.text } + text),
        if (waiting.any { it.sent }) Unsent.Unknown else returned,
        cameBack || waiting.isNotEmpty(),
        files.map { KeptFile(it.id, it.name, (it.state as? Attachment.State.There)?.path) },
    )

    /** All that may be sent from here yet. */
    val files: List<Attachment> get() = waiting.flatMap { it.files } + attachments

    /**
     * What was sent and is not in the conversation [messages], in order: each
     * message of the user newer than the last one before the first stands for
     * one of them.
     */
    fun missing(messages: List<ChatMessage>): List<Outgoing> {
        val lands = landing + waiting.filter { it.sent && it.after != null }
        val after = lands.firstOrNull()?.after ?: return waiting
        val arrived = messages.count { it.role == ChatRole.USER && it.seq.toLong() > after }
        return landing + waiting - lands.take(arrived).toSet()
    }

    /** The conversation has what landed, or never will. */
    fun landed() {
        landing = emptyList()
    }

    /** The conversation is not followed any more, and counts its messages anew when it is. */
    fun unfollowed() {
        landing = emptyList()
        waiting = waiting.map { it.copy(after = null) }
    }

    private fun known(prompt: WaitingPrompt) = waiting.find { it.key == prompt.key } ?: Outgoing(prompt.key, prompt.text)

    private fun joined(texts: List<String>) = texts.filter { it.isNotBlank() }.joinToString("\n\n")
}

/** Whether [session] is still there, as far as its machine has told. */
fun List<MachineState>.mayHave(session: SessionKey): Boolean {
    val machine = find { it.id == session.machineId } ?: return false
    return machine.snapshot == null || machine.sessions.any { it.id == session.sessionId }
}

/** Whether [session] may still take what is written to its agent: one that ended may have left its shell behind. */
fun List<MachineState>.mayTake(session: SessionKey): Boolean {
    val machine = find { it.id == session.machineId } ?: return false
    return machine.snapshot == null || machine.sessions.any { it.id == session.sessionId && it.agent != null }
}

/** A prompt with the files it is about in front, a path a line. */
fun promptOf(paths: List<String>, text: String): String =
    (paths + text.trim()).filter { it.isNotEmpty() }.joinToString("\n")

/**
 * The drafts of all sessions. They belong to the process: leaving a session
 * keeps what was typed, and a file goes on to its machine meanwhile. Their
 * text and files, and what waits for a machine that is away, are on the disk
 * as well, as Android ends the app without a word. Used on the main thread
 * alone.
 */
class Drafts(
    private val context: Context,
    private val hubs: HubRepository,
    private val sent: SentFiles,
    private val scope: CoroutineScope,
) {
    private val saved = Setting(
        context.getSharedPreferences("drafts", Context.MODE_PRIVATE),
        { getString(DRAFTS, null)?.let(::decode).orEmpty() },
        { putString(DRAFTS, encode(it)) },
    )
    private val drafts = saved.value.mapValuesTo(HashMap()) { (_, kept) -> Draft(kept) }
    private val listeners = HashMap<SessionKey, Listener>()

    /** The copies of the files, each under the id of its attachment: Android lets the app read what was picked only while it runs. */
    private val copies = File(context.noBackupFilesDir, "attached").apply { mkdirs() }

    /** What came back from sessions that have ended, to which nothing leads any more. */
    var stranded by mutableStateOf(emptyMap<SessionKey, Draft>())
        private set

    init {
        for ((session, draft) in drafts) {
            for (file in draft.attachments) {
                send(file, session.machineId, from = null) { if (file.state == Attachment.State.Sending) file.state = Attachment.State.Failed }
            }
        }
        scope.launch(Dispatchers.Main) { hubs.machines.collect(::sort) }
    }

    private fun sort(machines: List<MachineState>) {
        val now = drafts.filter { (session, draft) -> draft.homeless && !machines.mayTake(session) }
        if (now != stranded) stranded = now
    }

    fun of(session: SessionKey): Draft = drafts.getOrPut(session) { Draft() }

    /** Sends [session]'s draft, now or once its machine is there again; [after] as in [Outgoing.after]. */
    @Throws(HubException::class)
    fun send(session: SessionKey, after: Long?) {
        val draft = of(session)
        draft.sent(hubs.sendPrompt(session, draft.prompt, listeners.getOrPut(session) { Listener(session) }), after)
        keep()
    }

    /** Puts [prompt] back into [session]'s composer, unless it went out meanwhile. */
    @Throws(HubException::class)
    suspend fun takeBack(session: SessionKey, prompt: Outgoing) {
        if (!hubs.cancelPrompt(session.machineId, prompt.key)) return
        of(session).giveBack(listOf(prompt), why = null)
        keep()
    }

    /** The connection that was to send what waits for [machineId] is gone. */
    fun letGo(machineId: String) {
        scope.launch(Dispatchers.Main) {
            listeners.keys.removeAll { it.machineId == machineId }
            for ((session, draft) in drafts) if (session.machineId == machineId) draft.giveUp()
            keep()
        }
    }

    /** Has on the disk what is written and what waits now. */
    fun keep() {
        val machines = hubs.machines.value
        val kept = drafts.mapValues { it.value.kept() }.filter { (session, kept) -> !kept.empty && (kept.cameBack || machines.mayHave(session)) }
        if (kept != saved.value) saved.value = kept
        val used = drafts.values.flatMapTo(HashSet()) { draft -> draft.files.map { it.id } }
        for (copy in copies.list().orEmpty()) if (copy !in used) File(copies, copy).delete()
        sort(machines)
    }

    /** Has what is written to [session] on the disk while it is being written: the app may end in the middle of it. */
    suspend fun keepWhileWriting(session: SessionKey) {
        val draft = of(session)
        try {
            snapshotFlow { draft.kept() }.drop(1).conflate().collect {
                keep()
                delay(KEEP_MILLIS)
            }
        } finally {
            keep()
        }
    }

    /** Writes what was written to the session [from] into the composer of [to]. */
    fun move(from: SessionKey, to: SessionKey) {
        if (from == to) return
        val left = drafts.remove(from) ?: return
        val draft = of(to)
        draft.takeOver(left.text)
        draft.attachments.addAll(0, left.attachments)
        if (from.machineId != to.machineId) {
            // They are on the other machine: this one gets them, too.
            for (file in left.attachments) retry(draft, file, to.machineId) {}
        }
        keep()
    }

    /** Forgets what was written to [session]. */
    fun discard(session: SessionKey) {
        drafts -= session
        keep()
    }

    /** Hears what becomes of the prompts to [session]. Called on the client core's threads. */
    private inner class Listener(private val session: SessionKey) : PromptListener {
        override fun waiting(prompts: List<WaitingPrompt>) = hear { heard(prompts) }

        override fun returned(prompts: List<WaitingPrompt>, why: Unsent) = hear { returned(prompts, why) }

        private fun hear(change: Draft.() -> Unit) {
            scope.launch(Dispatchers.Main) {
                // What waited on a connection that was let go is back already.
                if (listeners[session] !== this@Listener) return@launch
                of(session).change()
                keep()
            }
        }
    }

    /** Attaches the file [uri] to [draft] and sends it to the machine. [refused] hears why it cannot be. */
    fun attach(draft: Draft, machineId: String, uri: Uri, refused: (String) -> Unit) {
        val attachment = Attachment(UUID.randomUUID().toString(), nameOf(uri))
        draft.attachments += attachment
        send(attachment, machineId, uri) { problem ->
            draft.attachments -= attachment
            refused(problem)
        }
    }

    fun remove(draft: Draft, attachment: Attachment) {
        attachment.job?.cancel()
        draft.attachments -= attachment
    }

    fun retry(draft: Draft, attachment: Attachment, machineId: String, refused: (String) -> Unit) {
        attachment.job?.cancel()
        attachment.state = Attachment.State.Sending
        send(attachment, machineId, from = null) { problem ->
            draft.attachments -= attachment
            refused(problem)
        }
    }

    /** Puts the file [uri] on the machine and returns where it is there. */
    @Throws(HubException::class, IOException::class)
    suspend fun upload(machineId: String, uri: Uri): String {
        val name = nameOf(uri)
        val (called, bytes) = withContext(Dispatchers.IO) { read(uri, name) }
        return hubs.upload(machineId, called, bytes)
    }

    /** Copies the file [from] where it was picked, or takes the copy there is, and has it on the machine unless it is there. */
    private fun send(attachment: Attachment, machineId: String, from: Uri?, refused: (String) -> Unit) {
        attachment.job = scope.launch(Dispatchers.Main) {
            try {
                val copy = File(copies, attachment.id)
                val (name, bytes) = withContext(Dispatchers.IO) {
                    if (from == null) {
                        read(Uri.fromFile(copy), attachment.name)
                    } else {
                        read(from, attachment.name).also { (_, bytes) -> copy.writeBytes(bytes) }
                    }
                }
                attachment.name = name
                attachment.size = bytes.size.toLong()
                attachment.preview = withContext(Dispatchers.Default) { if (isPicture(name)) decodePicture(bytes, PREVIEW_PX) else null }
                if (attachment.state is Attachment.State.There) return@launch
                hubs.machines.first { machines -> machines.any { it.id == machineId && it.connected } }
                val path = hubs.upload(machineId, name, bytes)
                // The message it goes with shows it, too.
                withContext(Dispatchers.IO) { sent.keep(machineId, path, name, bytes) }
                attachment.state = Attachment.State.There(path)
            } catch (_: HubException) {
                attachment.state = Attachment.State.Failed
            } catch (e: IOException) {
                refused(e.message.orEmpty())
            }
        }
    }

    /** The bytes of [uri] and the name they go by; a photo in a format agents do not read becomes a JPEG. */
    private fun read(uri: Uri, name: String): Pair<String, ByteArray> {
        val bytes = try {
            context.contentResolver.openInputStream(uri)?.use { input ->
                val out = ByteArrayOutputStream()
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val count = input.read(buffer)
                    if (count < 0) break
                    out.write(buffer, 0, count)
                    if (out.size() > MAX_BYTES) throw TooLarge()
                }
                out.toByteArray()
            }
        } catch (_: TooLarge) {
            throw IOException(context.getString(R.string.attach_too_large, name))
        } catch (_: IOException) {
            null
        } catch (_: SecurityException) {
            // The app that shared it took the permission back.
            null
        } ?: throw IOException(context.getString(R.string.attach_unreadable, name))
        val type = context.contentResolver.getType(uri).orEmpty()
        if (type != "image/heic" && type != "image/heif") return name to bytes
        val picture = decodePicture(bytes) ?: return name to bytes
        val out = ByteArrayOutputStream()
        picture.compress(Bitmap.CompressFormat.JPEG, 90, out)
        return "${name.substringBeforeLast('.')}.jpg" to out.toByteArray()
    }

    private class TooLarge : IOException()

    private fun nameOf(uri: Uri): String {
        val named = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
        return named ?: uri.lastPathSegment ?: context.getString(R.string.photo_name)
    }

    /** Where the camera app puts the next photo, or the picture [name] of a page goes; those taken before are gone once they were sent. */
    fun photoFile(name: String = "photo-${System.currentTimeMillis()}.jpg"): File {
        val folder = File(context.cacheDir, "photos").apply { mkdirs() }
        val old = System.currentTimeMillis() - DAY_MILLIS
        folder.listFiles()?.filter { it.lastModified() < old }?.forEach(File::delete)
        return File(folder, name)
    }

    private companion object {
        const val DAY_MILLIS = 24 * 60 * 60 * 1000L
        const val DRAFTS = "drafts"
        const val LATE = "late"
        const val UNKNOWN = "unknown"
        const val REFUSED = "refused"
        const val TOLD = "told"

        fun encode(drafts: Map<SessionKey, Kept>): String = JSONArray(
            drafts.map { (session, kept) ->
                val why = when (kept.why) {
                    null -> if (kept.cameBack) TOLD else ""
                    Unsent.Late -> LATE
                    Unsent.Unknown -> UNKNOWN
                    is Unsent.Refused -> REFUSED
                }
                val reason = (kept.why as? Unsent.Refused)?.reason.orEmpty()
                val files = JSONArray(kept.files.map { JSONArray(listOf(it.id, it.name, it.there.orEmpty())) })
                JSONArray(listOf(session.machineId, session.sessionId, kept.text, why, reason, files))
            },
        ).toString()

        fun decode(text: String): Map<SessionKey, Kept> {
            val saved = JSONArray(text)
            return List(saved.length(), saved::getJSONArray).associate {
                val why = when (it.optString(3)) {
                    LATE -> Unsent.Late
                    UNKNOWN -> Unsent.Unknown
                    REFUSED -> Unsent.Refused(it.getString(4))
                    else -> null
                }
                val files = it.optJSONArray(5) ?: JSONArray()
                SessionKey(it.getString(0), it.getString(1)) to Kept(
                    it.getString(2),
                    why,
                    cameBack = it.optString(3).isNotEmpty(),
                    List(files.length(), files::getJSONArray).map { file -> KeptFile(file.getString(0), file.getString(1), file.getString(2).ifEmpty { null }) },
                )
            }
        }
    }
}
