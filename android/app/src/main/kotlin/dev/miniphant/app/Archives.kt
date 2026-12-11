package dev.miniphant.app

import android.content.Context
import android.net.Uri
import java.io.File
import java.io.IOException
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.ArchiveException
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.ImportOutcome

/** Where an export or import of a bot stands. One runs at a time. */
sealed interface ArchiveTask {
    /** Bytes moved so far, of [total]; [total] is 0 until it is known. */
    data class Moving(val export: Boolean, val title: String, val done: Long, val total: Long) : ArchiveTask

    /** The archive of [title] is in [file], in the app's own storage, to be handed on through the share sheet. */
    data class Exported(val title: String, val file: File) : ArchiveTask

    /** Nothing was imported: the archive asks for what [reasons] say, which only the user can vouch for. */
    data class NeedsTrust(val machineId: String, val reasons: List<String>, val choice: ImportChoice) : ArchiveTask

    /** The machine already has a bot named [name]. */
    data class NameTaken(val machineId: String, val name: String, val choice: ImportChoice) : ArchiveTask

    data class Imported(val bot: BotKey, val notes: List<String>) : ArchiveTask

    data class Failed(val export: Boolean, val problem: String) : ArchiveTask
}

/** What the user decided about an import so far. */
data class ImportChoice(val name: String? = null, val replace: Boolean = false, val trust: Boolean = false)

/**
 * Exports bots to archives and imports them, for as long as the process
 * lives rather than a screen: a rotation or leaving the screen does not end
 * a transfer. Archives are kept in the app's cache only; an export leaves it
 * through the share sheet, an import is copied in from what the picker gave.
 */
class Archives(context: Context, private val hubs: HubRepository, private val scope: CoroutineScope) {
    private val resolver = context.contentResolver
    private val resources = context.resources
    private val folder = File(context.cacheDir, "archives")
    private val state = MutableStateFlow<ArchiveTask?>(null)
    private var job: Job? = null

    val task: StateFlow<ArchiveTask?> = state.asStateFlow()

    /** Writes [bot]'s archive to the cache, replacing earlier ones, then reports [ArchiveTask.Exported]. */
    fun export(bot: BotKey, title: String) = start(export = true, title) {
        val file = File(fresh(), "${bot.name}-${LocalDate.now()}.zip")
        hubs.exportBot(bot, file) { done, total -> moving(export = true, title, done, total) }
        state.value = ArchiveTask.Exported(title, file)
    }

    /** Copies the archive the picker gave into the cache and offers it to [machineId], called [title] meanwhile. */
    fun import(machineId: String, from: Uri, title: String) = start(export = false, title) {
        val file = File(fresh(), IMPORTED)
        copy(from, file)
        offer(machineId, file, title, ImportChoice())
    }

    /** Offers the copied archive again with what the user decided since. */
    fun importAgain(machineId: String, title: String, choice: ImportChoice) =
        start(export = false, title) { offer(machineId, File(folder, IMPORTED), title, choice) }

    /** Stops what runs; an export's partial file is removed by the core. */
    fun cancel() {
        job?.cancel()
        dismiss()
    }

    /** The outcome was seen. Archives stay in the cache until the next transfer, for the app they were shared with. */
    fun dismiss() {
        state.value = null
    }

    private suspend fun offer(machineId: String, file: File, title: String, choice: ImportChoice) {
        val outcome = try {
            hubs.importBot(machineId, file, choice.name, choice.replace, choice.trust) { done, total ->
                moving(export = false, title, done, total)
            }
        } catch (e: ArchiveException.Refused) {
            // A hub before protocol 6 says a taken name only in its sentence.
            val taken = TAKEN.find(e.message.orEmpty())
            if (taken != null && !choice.replace) {
                state.value = ArchiveTask.NameTaken(machineId, taken.groupValues[1], choice)
                return
            }
            throw e
        }
        state.value = when (outcome) {
            is ImportOutcome.Imported -> {
                file.delete()
                ArchiveTask.Imported(BotKey(machineId, outcome.bot), outcome.notes)
            }
            is ImportOutcome.NeedsTrust -> ArchiveTask.NeedsTrust(machineId, outcome.reasons, choice)
            is ImportOutcome.NameTaken -> ArchiveTask.NameTaken(machineId, outcome.name, choice)
        }
    }

    private fun start(export: Boolean, title: String, work: suspend () -> Unit) {
        job?.cancel()
        state.value = ArchiveTask.Moving(export, title, 0, 0)
        job = scope.launch {
            try {
                work()
            } catch (e: ArchiveException) {
                state.value = ArchiveTask.Failed(export, e.message.orEmpty())
            } catch (e: HubException) {
                state.value = ArchiveTask.Failed(export, e.message.orEmpty())
            } catch (e: IOException) {
                state.value = ArchiveTask.Failed(export, e.message.orEmpty())
            }
        }
    }

    private fun moving(export: Boolean, title: String, done: Long, total: Long) {
        // A late report of a cancelled transfer must not bring its progress back.
        if (state.value is ArchiveTask.Moving) state.value = ArchiveTask.Moving(export, title, done, total)
    }

    /** The cache folder, emptied of earlier archives, which hold private conversations. */
    private suspend fun fresh(): File = withContext(Dispatchers.IO) {
        folder.deleteRecursively()
        folder.mkdirs()
        folder
    }

    private suspend fun copy(from: Uri, to: File) = withContext(Dispatchers.IO) {
        val input = resolver.openInputStream(from) ?: throw IOException(resources.getString(R.string.archive_unreadable))
        input.use { source ->
            to.outputStream().use { sink ->
                val buffer = ByteArray(BUFFER)
                var copied = 0L
                while (true) {
                    // A cancelled import stops copying.
                    ensureActive()
                    val read = source.read(buffer)
                    if (read < 0) break
                    copied += read
                    if (copied > MAX_ARCHIVE_BYTES) throw IOException(resources.getString(R.string.archive_too_large))
                    sink.write(buffer, 0, read)
                }
            }
        }
    }

    private companion object {
        const val IMPORTED = "import.zip"
        const val BUFFER = 256 * 1024
        const val MAX_ARCHIVE_BYTES = 256L * 1024 * 1024

        /** How a hub before protocol 6 refuses an archive whose bot has the name of one it has. */
        val TAKEN = Regex("a bot named `([a-z0-9-]+)` already exists")
    }
}
