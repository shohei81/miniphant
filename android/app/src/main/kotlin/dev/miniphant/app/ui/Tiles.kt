package dev.miniphant.app.ui

import android.graphics.Bitmap
import android.text.format.Formatter
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import dev.miniphant.app.Attachment
import dev.miniphant.app.R
import dev.miniphant.app.SentFiles
import dev.miniphant.app.SessionKey
import dev.miniphant.app.decodePicture
import dev.miniphant.app.kindOf
import dev.miniphant.app.pictured
import dev.miniphant.app.openElsewhere
import dev.miniphant.app.share
import java.io.File
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.MessageFile

/** The files that go with the messages of the session on screen. */
class FilesOf(private val sent: SentFiles, private val session: SessionKey) {
    fun smallNow(file: MessageFile): Bitmap? = sent.smallNow(session, file)

    suspend fun small(file: MessageFile): Bitmap? = sent.small(session, file)

    suspend fun whole(file: MessageFile, anew: Boolean = false): File? = sent.whole(session, file, anew)
}

val LocalFilesOf = staticCompositionLocalOf<FilesOf?> { null }

/** What was sent along with a message, a tile each; a tap shows one. */
@Composable
fun SentTiles(files: List<MessageFile>, modifier: Modifier = Modifier) {
    val of = LocalFilesOf.current ?: return
    var opened by remember { mutableStateOf<MessageFile?>(null) }
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8, Alignment.End),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
    ) {
        for (file in files) {
            val label = stringResource(R.string.open_named, file.name)
            val open = Modifier.clickable(enabled = file.size != null, onClickLabel = label, role = Role.Button) { opened = file }
            // A picture that cannot be had is named like any other file.
            var missing by remember(file) { mutableStateOf(!file.pictured) }
            if (missing) {
                NamedTile(file.name, file.size?.toLong(), open)
            } else {
                val small by produceState(of.smallNow(file), file) {
                    value = value ?: of.small(file)
                    missing = value == null
                }
                PictureTile(small, open.semantics { contentDescription = file.name }) { if (small == null) Spinner(Modifier.align(Alignment.Center)) }
            }
        }
    }
    opened?.let { file -> SentFile(file, of, onDismiss = { opened = null }) }
}

/** What is about to be sent, a tile each, with the way to leave it out; a tap shows a picture, or tries again what did not arrive. */
@Composable
fun AttachedTiles(attachments: List<Attachment>, onRemove: (Attachment) -> Unit, onRetry: (Attachment) -> Unit, modifier: Modifier = Modifier) {
    val of = LocalFilesOf.current
    var opened by remember { mutableStateOf<MessageFile?>(null) }
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
    ) {
        for (attachment in attachments) {
            val state = attachment.state
            val size = attachment.size
            val preview = attachment.preview
            val spoken = when (state) {
                Attachment.State.Sending -> stringResource(R.string.attach_uploading, attachment.name)
                Attachment.State.Failed -> stringResource(R.string.attach_failed, attachment.name)
                is Attachment.State.There -> attachment.name
            }
            val tap = Modifier
                .clickable(enabled = state == Attachment.State.Failed || (state is Attachment.State.There && of != null), role = Role.Button) {
                    if (state is Attachment.State.There) {
                        opened = MessageFile(attachment.name, state.path, preview != null, size?.toULong())
                    } else {
                        onRetry(attachment)
                    }
                }
                .semantics { contentDescription = spoken }
            Box {
                if (preview != null) {
                    PictureTile(preview, tap) {
                        if (state !is Attachment.State.There) OnPicture(Modifier.align(Alignment.Center)) { Arriving(state) }
                    }
                } else {
                    NamedTile(attachment.name, size, tap, room = true, failed = state == Attachment.State.Failed) {
                        if (state is Attachment.State.There) FileMark(attachment.name) else Arriving(state)
                    }
                }
                // What takes the finger is larger than what shows.
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        .size(Theme.size.removeArea)
                        .clickable(interactionSource = null, indication = null, role = Role.Button) { onRemove(attachment) }
                        .padding(Theme.space.x4),
                    contentAlignment = Alignment.TopEnd,
                ) {
                    OnPicture {
                        Icon(painterResource(R.drawable.ic_x), stringResource(R.string.attach_remove, attachment.name), Modifier.size(Theme.space.x12), tint = Theme.colors.secondary)
                    }
                }
            }
        }
    }
    val file = opened
    if (file != null && of != null) SentFile(file, of, onDismiss = { opened = null })
}

/** A small round ground, on which a sign can be seen over any picture. */
@Composable
private fun OnPicture(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(
        modifier
            .size(Theme.space.x18)
            .background(Theme.colors.raised, CircleShape)
            .border(Theme.size.line, Theme.colors.line, CircleShape),
        contentAlignment = Alignment.Center,
    ) { content() }
}

/** It is on its way, or did not arrive and can be sent again. */
@Composable
private fun Arriving(state: Attachment.State) {
    if (state == Attachment.State.Failed) {
        Icon(painterResource(R.drawable.ic_refresh_cw), null, Modifier.size(Theme.space.x12), tint = Theme.colors.danger)
    } else {
        Spinner(Modifier.size(Theme.space.x12))
    }
}

/** A picture in its own proportions, as far as the height of a tile allows. */
@Composable
private fun PictureTile(picture: Bitmap?, modifier: Modifier, over: @Composable BoxScope.() -> Unit) {
    val width = picture?.let { Theme.size.file * (it.width.toFloat() / it.height) } ?: Theme.size.file
    Box(
        Modifier
            .height(Theme.size.file)
            .width(width.coerceIn(Theme.size.fileLeast, Theme.size.fileMost))
            .clip(Control)
            .background(Theme.colors.fill)
            .then(modifier),
    ) {
        if (picture != null) {
            val image = remember(picture) { picture.asImageBitmap() }
            Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        }
        Box(Modifier.fillMaxSize().border(Theme.size.line, Theme.colors.line, Control))
        over()
    }
}

@Composable
private fun FileMark(name: String) {
    Icon(painterResource(iconOfFile(name)), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.secondary)
}

/** A file by its icon, its name, and its kind and size; [room] is for the sign in its corner. */
@Composable
private fun NamedTile(
    name: String,
    size: Long?,
    modifier: Modifier,
    room: Boolean = false,
    failed: Boolean = false,
    leading: @Composable () -> Unit = { FileMark(name) },
) {
    val weighs = size?.let { Formatter.formatShortFileSize(LocalContext.current, it) }
    Row(
        Modifier
            .height(Theme.size.file)
            .widthIn(max = Theme.size.fileNamed)
            .clip(Control)
            .background(Theme.colors.fill)
            .then(modifier)
            .padding(start = Theme.space.x12, end = if (room) Theme.space.x32 else Theme.space.x14),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(Theme.size.rowIcon).fillMaxHeight(), contentAlignment = Alignment.Center) { leading() }
        Column {
            Text(
                name,
                style = Theme.type.label,
                color = if (failed) Theme.colors.danger else Theme.colors.ink,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
            )
            val about = listOfNotNull(kindOf(name), weighs).joinToString(" · ")
            if (about.isNotEmpty()) Text(about, style = Theme.type.caption, color = Theme.colors.secondary, maxLines = 1)
        }
    }
}

/** What a file of a message holds, as far as this phone can show it. */
private sealed interface Held {
    class Drawn(val picture: Bitmap) : Held

    class Words(val text: String) : Held

    data object Other : Held

    /** The machine does not give it. */
    data object Gone : Held
}

/** The most of a text that is shown. */
private const val TEXT_BYTES = 8 * 1024 * 1024L

private fun heldBy(file: File): Held {
    if (file.length() == 0L) return Held.Words("")
    decodePicture(file)?.let { return Held.Drawn(it) }
    if (file.length() > TEXT_BYTES) return Held.Other
    return try {
        Held.Words(Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(file.readBytes())).toString()).takeUnless { '\u0000' in it.text } ?: Held.Other
    } catch (_: CharacterCodingException) {
        Held.Other
    }
}

/** One file of a message over the whole screen: a picture to look at closely, a text to read; another app can have any of them. */
@Composable
private fun SentFile(file: MessageFile, of: FilesOf, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var kept by remember(file) { mutableStateOf<File?>(null) }
    FullScreen(onDismiss) {
        Page(
            top = {
                DetailBar(file.name, onDismiss, backIcon = R.drawable.ic_x) {
                    IconAction(R.drawable.ic_share, stringResource(R.string.share), onClick = { kept?.let(context::share) }, enabled = kept != null)
                }
            },
        ) { padding ->
            Box(Modifier.fillMaxSize().padding(padding)) {
                WholeFile(file, of, onDismiss = onDismiss, onKept = { kept = it })
            }
        }
    }
}

/**
 * What [file] holds, fetched whole, always from its machine if it is wanted
 * [anew]: a picture, a text at the [line] of it that was looked for, or the
 * way to an app that can show it.
 */
@Composable
fun WholeFile(
    file: MessageFile,
    of: FilesOf,
    line: Int? = null,
    anew: Boolean = false,
    onDismiss: () -> Unit = {},
    onKept: (File) -> Unit = {},
) {
    val context = LocalContext.current
    var tries by remember(file) { mutableIntStateOf(0) }
    var kept by remember(file) { mutableStateOf<File?>(null) }
    val held by produceState<Held?>(null, file, tries) {
        value = null
        val whole = of.whole(file, anew)
        kept = whole
        whole?.let(onKept)
        value = if (whole == null) Held.Gone else withContext(Dispatchers.IO) { heldBy(whole) }
    }
    when (val shown = held) {
        null -> Loading(stringResource(R.string.reading_file))
        is Held.Drawn -> Zoomed(remember(shown) { shown.picture.asImageBitmap() }, file.name, onDismiss)
        is Held.Words -> TextOf(file.name, shown.text, line)
        Held.Other -> EmptyState(stringResource(R.string.file_not_text)) {
            PillButton(stringResource(R.string.open), { kept?.let(context::openElsewhere) }, small = true)
        }
        Held.Gone -> EmptyState(stringResource(R.string.file_gone)) {
            PillButton(stringResource(R.string.try_again), { tries++ }, small = true)
        }
    }
}
