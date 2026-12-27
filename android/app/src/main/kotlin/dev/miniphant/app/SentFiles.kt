package dev.miniphant.app

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.util.LruCache
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.MessageFile

/** The largest picture that is fetched to be shown. */
private const val PICTURE_BYTES = 20uL * 1024uL * 1024uL

/** How much of what was fetched is kept. */
private const val KEPT_BYTES = 200L * 1024 * 1024

/** The longest side of a small picture, in pixels. */
private const val SMALL_PX = 384

/**
 * The files that go with messages, as far as this phone has them: what it
 * sent itself, and what it fetched from their machines, one at a time. They
 * lie in the cache folder, where Android may take them back.
 */
class SentFiles(private val cache: File, private val download: suspend (SessionKey, path: String) -> ByteArray) {
    private val folder = File(cache, "sent")
    private val fetching = Mutex()
    private val small by lazy { LruCache<String, Bitmap>(64) }

    /** Keeps [bytes], which are the file at [path] on the machine from now on. */
    fun keep(machineId: String, path: String, name: String, bytes: ByteArray) {
        try {
            write(placeOf(machineId, path, bytes.size.toULong(), name), bytes)
        } catch (_: IOException) {
            // Without room for it, it is fetched when it is needed.
        }
    }

    /** The small picture of [file] if it is at hand. */
    fun smallNow(session: SessionKey, file: MessageFile): Bitmap? = small[keyOf(session.machineId, file.path, file.size)]

    /** The small picture of [file]; null when it cannot be had. */
    suspend fun small(session: SessionKey, file: MessageFile): Bitmap? =
        smallNow(session, file) ?: whole(session, file)?.let { kept ->
            withContext(Dispatchers.IO) { decodePicture(kept, SMALL_PX) }
                ?.also { small.put(keyOf(session.machineId, file.path, file.size), it) }
        }

    /** [file] as it is, from here or from its machine, always from there if it is wanted [anew]; null when it cannot be had. */
    suspend fun whole(session: SessionKey, file: MessageFile, anew: Boolean = false): File? {
        val size = file.size ?: return null
        val place = placeOf(session.machineId, file.path, size, file.name)
        fun kept() = if (anew) null else keptAt(place)
        return withContext(Dispatchers.IO) {
            kept() ?: fetching.withLock {
                // Another tile may have fetched it meanwhile.
                kept() ?: try {
                    place.also { write(it, download(session, file.path)) }
                } catch (_: HubException) {
                    null
                } catch (_: IOException) {
                    null
                }
            }
        }
    }

    /** What this phone sent is here under the name it had here. */
    private fun keptAt(place: File): File? = place.parentFile?.listFiles()?.firstOrNull()

    /** Written beside its place first, so that what is there is whole. */
    private fun write(place: File, bytes: ByteArray) {
        val part = File.createTempFile("part", null, cache)
        try {
            part.writeBytes(bytes)
            place.parentFile?.mkdirs()
            if (!part.renameTo(place)) throw IOException("no place for $place")
        } finally {
            part.delete()
        }
        prune()
    }

    /** Lets go of the oldest until the rest is within bounds. */
    private fun prune() {
        val kept = folder.listFiles().orEmpty().sortedByDescending(File::lastModified)
        var total = 0L
        for (one in kept) {
            total += one.listFiles().orEmpty().sumOf(File::length)
            if (total > KEPT_BYTES) one.deleteRecursively()
        }
    }

    /** Each file has a folder of its own, so that it keeps its name for the app it is handed to. */
    private fun placeOf(machineId: String, path: String, size: ULong, name: String): File {
        val key = MessageDigest.getInstance("SHA-256").digest(keyOf(machineId, path, size).encodeToByteArray())
        val plain = name.substringAfterLast('/').takeUnless { it.isEmpty() || it == "." || it == ".." } ?: "file"
        return File(File(folder, key.joinToString("") { "%02x".format(it) }), plain)
    }

    private fun keyOf(machineId: String, path: String, size: ULong?) = "$machineId $size $path"
}

/** Whether a small picture stands for it; one that is gone or too large is named instead. */
val MessageFile.pictured: Boolean get() = picture && size.let { it != null && it <= PICTURE_BYTES }

/** What kind of file it is, as its name says: `PDF`. */
fun kindOf(name: String): String? = name.substringAfterLast('/').substringAfterLast('.', "").uppercase().takeIf { it.length in 1..5 }

/** Opens [file], which is in the cache, in another app: one that shows its kind, or else one that takes it. */
fun Context.openElsewhere(file: File) {
    val uri = FileProvider.getUriForFile(this, "$packageName.photos", file)
    val view = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, contentResolver.getType(uri) ?: "application/octet-stream")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        startActivity(view)
    } catch (_: ActivityNotFoundException) {
        share(file)
    }
}

/** Hands [file], which is in the cache, to another app. */
fun Context.share(file: File) {
    val uri = FileProvider.getUriForFile(this, "$packageName.photos", file)
    val send = Intent(Intent.ACTION_SEND)
        .setType(contentResolver.getType(uri) ?: "application/octet-stream")
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // The one that chooses shows it, too.
    send.clipData = ClipData.newRawUri(null, uri)
    startActivity(Intent.createChooser(send, null))
}
