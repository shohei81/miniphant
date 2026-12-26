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
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.HubException

/** The largest file a hub takes, as the protocol has it. */
private const val MAX_BYTES = 32 * 1024 * 1024

private const val PREVIEW_PX = 384

/** A file of this phone on its way to a machine, for an agent to read there. */
@Stable
class Attachment(val id: Long, val uri: Uri, val name: String) {
    sealed interface State {
        data object Sending : State

        /** Where it is on the machine. */
        data class There(val path: String) : State

        /** The machine did not take it; trying again may help. */
        data object Failed : State
    }

    var state by mutableStateOf<State>(State.Sending)
    var preview by mutableStateOf<Bitmap?>(null)

    /** In bytes, once it was read. */
    var size by mutableStateOf<Long?>(null)
    internal var job: Job? = null
}

/** What the user is about to send to one session. */
@Stable
class Draft {
    var text by mutableStateOf("")
    val attachments = mutableStateListOf<Attachment>()

    /** Why the session's first message still waits here, in the hub's words. */
    var unsent by mutableStateOf<String?>(null)

    /** Every attached file is on the machine. */
    val complete: Boolean get() = attachments.all { it.state is Attachment.State.There }

    val empty: Boolean get() = text.isBlank() && attachments.isEmpty()

    /** What goes to the agent. */
    val prompt: String
        get() = promptOf(attachments.mapNotNull { (it.state as? Attachment.State.There)?.path }, text)
}

/** A prompt with the files it is about in front, a path a line. */
fun promptOf(paths: List<String>, text: String): String =
    (paths + text.trim()).filter { it.isNotEmpty() }.joinToString("\n")

/**
 * The drafts of all sessions. They belong to the process: leaving a session
 * keeps what was typed, and a file goes on to its machine meanwhile.
 */
class Drafts(
    private val context: Context,
    private val hubs: HubRepository,
    private val sent: SentFiles,
    private val scope: CoroutineScope,
) {
    private val drafts = HashMap<SessionKey, Draft>()
    private val ids = AtomicLong()

    fun of(session: SessionKey): Draft = drafts.getOrPut(session) { Draft() }

    /** Attaches the file [uri] to [draft] and sends it to the machine. [refused] hears why it cannot be. */
    fun attach(draft: Draft, machineId: String, uri: Uri, refused: (String) -> Unit) {
        val attachment = Attachment(ids.incrementAndGet(), uri, nameOf(uri))
        draft.attachments += attachment
        send(attachment, machineId) { problem ->
            draft.attachments -= attachment
            refused(problem)
        }
    }

    fun remove(draft: Draft, attachment: Attachment) {
        attachment.job?.cancel()
        draft.attachments -= attachment
    }

    fun retry(draft: Draft, attachment: Attachment, machineId: String, refused: (String) -> Unit) =
        send(attachment, machineId) { problem ->
            draft.attachments -= attachment
            refused(problem)
        }

    /** Puts the file [uri] on the machine and returns where it is there. */
    @Throws(HubException::class, IOException::class)
    suspend fun upload(machineId: String, uri: Uri): String {
        val name = nameOf(uri)
        val (called, bytes) = withContext(Dispatchers.IO) { read(uri, name) }
        return hubs.upload(machineId, called, bytes)
    }

    private fun send(attachment: Attachment, machineId: String, refused: (String) -> Unit) {
        attachment.state = Attachment.State.Sending
        attachment.job = scope.launch(Dispatchers.Main) {
            try {
                val (name, bytes) = withContext(Dispatchers.IO) { read(attachment.uri, attachment.name) }
                attachment.size = bytes.size.toLong()
                attachment.preview = withContext(Dispatchers.Default) { if (isPicture(name)) decodePicture(bytes, PREVIEW_PX) else null }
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
        val picture = decodePicture(bytes, Int.MAX_VALUE) ?: return name to bytes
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

    /** Where the camera app puts the next photo; photos taken before are gone once they were sent. */
    fun photoFile(): File {
        val folder = File(context.cacheDir, "photos").apply { mkdirs() }
        val old = System.currentTimeMillis() - DAY_MILLIS
        folder.listFiles()?.filter { it.lastModified() < old }?.forEach(File::delete)
        return File(folder, "photo-${System.currentTimeMillis()}.jpg")
    }

    private companion object {
        const val DAY_MILLIS = 24 * 60 * 60 * 1000L
    }
}
