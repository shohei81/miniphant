package dev.miniphant.app.ui

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import dev.miniphant.app.HubRepository
import dev.miniphant.app.PagePlace
import dev.miniphant.app.R
import dev.miniphant.app.SentFiles
import dev.miniphant.app.SessionKey
import dev.miniphant.app.folderName
import dev.miniphant.app.isPicture
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.FileBody
import uniffi.mphant_ffi.FileKind
import uniffi.mphant_ffi.FileText
import uniffi.mphant_ffi.Folder
import uniffi.mphant_ffi.FoundFiles
import uniffi.mphant_ffi.FoundText
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.MessageFile

/** How long a search waits for the next letter before it asks the hub. */
private const val TYPED_MILLIS = 200L

/** What is fetched whole without being asked for: over the air it takes a moment. */
private val UNASKED_BYTES = 5uL * 1024uL * 1024uL

/** The largest file a hub hands over. */
private val TRANSFER_BYTES = 32uL * 1024uL * 1024uL

/** A session's files as a page. */
@Composable
fun FilesScreen(hubs: HubRepository, sent: SentFiles, session: SessionOf, onBack: () -> Unit) {
    var refreshTick by rememberSaveable { mutableIntStateOf(0) }
    val files = remember(session.key) { SessionFiles(hubs, session.key) }
    Page(
        top = {
            DetailBar(stringResource(R.string.files), onBack, second = session.name) {
                IconAction(R.drawable.ic_refresh_cw, stringResource(R.string.refresh), onClick = { refreshTick++ })
            }
        },
        keyboard = true,
    ) { padding ->
        CompositionLocalProvider(LocalFiles provides files, LocalFilesOf provides remember(session.key) { FilesOf(sent, session.key) }) {
            FilesPane(hubs, session.key, session.machine.connected, session.known?.cwd, refreshTick, Modifier.fillMaxSize().padding(padding))
        }
    }
}

/** The file at [path] in the session's folder as a page of its own. */
@Composable
fun FilePage(hubs: HubRepository, sent: SentFiles, session: SessionOf, path: String, onBack: () -> Unit) {
    BackHandler(onBack = onBack)
    val files = remember(session.key) { SessionFiles(hubs, session.key) }
    Page(top = { DetailBar(folderName(path), onBack, second = path) }) { padding ->
        CompositionLocalProvider(LocalFiles provides files, LocalFilesOf provides remember(session.key) { FilesOf(sent, session.key) }) {
            Box(Modifier.fillMaxSize().padding(padding)) {
                FileView(hubs, session.key, path, line = null, session.machine.connected, refreshTick = 0)
            }
        }
    }
}

/**
 * The session's working folder: a search over it, by name or by what the
 * files say, and without one the folder as a list with its path above it. A
 * file opens in place: text with its line numbers, Markdown laid out,
 * pictures drawn.
 */
@Composable
private fun FilesPane(hubs: HubRepository, key: SessionKey, connected: Boolean, cwd: String?, refreshTick: Int, modifier: Modifier) {
    // The file shown and the line looked for, over the folder or the search it was opened from.
    var opened by rememberSaveable(key) { mutableStateOf<String?>(null) }
    var line by rememberSaveable(key) { mutableStateOf<Int?>(null) }
    var folder by rememberSaveable(key) { mutableStateOf("") }
    var query by rememberSaveable(key) { mutableStateOf("") }
    var inText by rememberSaveable(key) { mutableStateOf(false) }
    val root = cwd?.let(::folderName) ?: stringResource(R.string.files)
    BackHandler(enabled = opened != null || query.isNotEmpty() || folder.isNotEmpty()) {
        when {
            opened != null -> opened = null
            query.isNotEmpty() -> query = ""
            else -> folder = folder.substringBeforeLast('/', "")
        }
    }
    val links = LocalPageLinks.current
    fun open(path: String, at: Int? = null) {
        // It is looked at as a page; one that a line was found in is read.
        val page = links?.of(path)
        if (at == null && page is PagePlace.InFile) return links.open(page)
        opened = path
        line = at
    }
    Column(modifier) {
        val file = opened
        if (file != null) {
            Path(root, file) {
                opened = null
                query = ""
                folder = it
            }
            Line()
            FileView(hubs, key, file, line, connected, refreshTick)
            return@Column
        }
        SearchField(
            query,
            { query = it },
            stringResource(R.string.search_files),
            Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x8),
        )
        if (query.isNotBlank()) {
            Segments(
                listOf(false, true),
                selected = inText,
                onSelect = { inText = it },
                Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
            ) { stringResource(if (it) R.string.search_files_text else R.string.search_files_names) }
            if (inText) FoundLines(hubs, key, query.trim(), connected, ::open) else FoundNames(hubs, key, query.trim(), connected) { open(it) }
        } else {
            Path(root, folder) { folder = it }
            Line()
            FolderView(hubs, key, folder, connected, refreshTick, onFolder = { folder = it }, onFile = { open(it) })
        }
    }
}

/** The icon of a file's type, or a folder's. */
@Composable
private fun FileIcon(path: String, folder: Boolean = false) {
    Icon(
        painterResource(if (folder) R.drawable.ic_folder else iconOfFile(path)),
        null,
        Modifier.size(Theme.size.rowIcon),
        tint = Theme.colors.secondary,
    )
}

/** The way from the working folder, called [root], to [path]; each folder on it can be tapped. */
@Composable
private fun Path(root: String, path: String, onFolder: (String) -> Unit) {
    val parts = path.split('/').filter { it.isNotEmpty() }
    val scroll = rememberScrollState()
    LaunchedEffect(path, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(Modifier.fillMaxWidth().horizontalScroll(scroll).padding(horizontal = Theme.space.x10)) {
        for ((index, step) in (listOf(root) + parts).withIndex()) {
            val last = index == parts.size
            if (index > 0) Text("/", Modifier.padding(vertical = Theme.space.x12), style = Theme.type.second, color = Theme.colors.tertiary)
            Text(
                step,
                Modifier
                    .clickable(enabled = !last) { onFolder(parts.take(index).joinToString("/")) }
                    .padding(horizontal = Theme.space.x6, vertical = Theme.space.x12),
                style = Theme.type.second,
                color = if (last) Theme.colors.ink else Theme.colors.secondary,
                maxLines = 1,
            )
        }
    }
}

/** What the hub answered to something a pane shows, or its refusal. */
private class Answer<T>(val value: T?, val problem: String?)

/** Asks the hub with [ask] for each new set of [keys] while [connected], after [wait]; the last answer stays until the next. */
@Composable
private fun <T> rememberAnswer(vararg keys: Any?, connected: Boolean, wait: Long = 0, ask: suspend () -> T): Answer<T>? {
    var answer by remember { mutableStateOf<Answer<T>?>(null) }
    LaunchedEffect(*keys, connected) {
        if (!connected) return@LaunchedEffect
        delay(wait)
        answer = try {
            Answer(ask(), null)
        } catch (e: HubException) {
            Answer(null, e.message.orEmpty())
        }
    }
    return answer
}

@Composable
private fun FolderView(
    hubs: HubRepository,
    key: SessionKey,
    path: String,
    connected: Boolean,
    refreshTick: Int,
    onFolder: (String) -> Unit,
    onFile: (String) -> Unit,
) {
    val answer = rememberAnswer<Folder>(key, path, refreshTick, connected = connected) { hubs.folder(key, path) }
    val folder = answer?.value?.takeIf { it.path == path }
    fun below(name: String) = if (path.isEmpty()) name else "$path/$name"
    when {
        answer?.problem != null -> Problem(answer.problem, rail = Theme.space.x16)
        folder == null -> Loading(stringResource(R.string.reading_folder), rail = Theme.space.x16)
        folder.entries.isEmpty() -> EmptyState(stringResource(R.string.folder_empty))
        else -> LazyColumn(Modifier.fillMaxSize()) {
            items(folder.entries, key = { it.name }) { entry ->
                val isFolder = entry.kind == FileKind.FOLDER
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = Theme.size.row)
                        .clickable(enabled = entry.kind != FileKind.LINK) {
                            if (isFolder) onFolder(below(entry.name)) else onFile(below(entry.name))
                        }
                        .padding(horizontal = Theme.space.x16),
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x14),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    FileIcon(entry.name, folder = isFolder)
                    Text(
                        entry.name,
                        Modifier.weight(1f),
                        style = Theme.type.body,
                        color = if (entry.kind == FileKind.LINK) Theme.colors.tertiary else Theme.colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                    )
                    if (isFolder) {
                        EndIcon(R.drawable.ic_chevron_right)
                    }
                    if (entry.kind == FileKind.FILE) {
                        Text(
                            Formatter.formatShortFileSize(LocalContext.current, (entry.size ?: 0u).toLong()),
                            style = Theme.type.label,
                            color = Theme.colors.tertiary,
                        )
                    }
                }
            }
            if (folder.truncated) item { Note(stringResource(R.string.more_files), rail = Theme.space.x16) }
        }
    }
}

@Composable
private fun FoundNames(hubs: HubRepository, key: SessionKey, query: String, connected: Boolean, onFile: (String) -> Unit) {
    val answer = rememberAnswer<FoundFiles>(key, query, connected = connected, wait = TYPED_MILLIS) { hubs.findFiles(key, query) }
    val found = answer?.value
    when {
        answer?.problem != null -> Problem(answer.problem, rail = Theme.space.x16)
        found == null -> Loading(stringResource(R.string.reading_folder), rail = Theme.space.x16)
        found.files.isEmpty() -> EmptyState(stringResource(R.string.search_none))
        else -> LazyColumn(Modifier.fillMaxSize()) {
            items(found.files, key = { it }) { path ->
                ListRow(folderName(path), path.substringBeforeLast('/', "").ifEmpty { null }, onClick = { onFile(path) }) { FileIcon(path) }
            }
            if (found.truncated) item { Note(stringResource(R.string.search_files_more)) }
        }
    }
}

@Composable
private fun FoundLines(hubs: HubRepository, key: SessionKey, query: String, connected: Boolean, onFile: (String, Int) -> Unit) {
    val answer = rememberAnswer<FoundText>(key, query, connected = connected, wait = TYPED_MILLIS) { hubs.findText(key, query) }
    val found = answer?.value
    when {
        answer?.problem != null -> Problem(answer.problem, rail = Theme.space.x16)
        found == null -> Loading(stringResource(R.string.reading_folder), rail = Theme.space.x16)
        found.matches.isEmpty() -> EmptyState(stringResource(R.string.search_none))
        else -> LazyColumn(Modifier.fillMaxSize()) {
            items(found.matches) { match ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clickable { onFile(match.path, match.line.toInt()) }
                        .padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                ) {
                    Text(
                        highlighted(AnnotatedString(match.text.trim()), Highlight(query)),
                        style = Theme.type.code,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        "${match.path}:${match.line}",
                        style = Theme.type.label,
                        color = Theme.colors.secondary,
                        maxLines = 1,
                        overflow = TextOverflow.StartEllipsis,
                    )
                }
            }
            if (found.truncated) item { Note(stringResource(R.string.search_files_more), rail = Theme.space.x16) }
        }
    }
}

/** One file, at the [line] of it that was looked for. */
@Composable
private fun FileView(hubs: HubRepository, key: SessionKey, path: String, line: Int?, connected: Boolean, refreshTick: Int) {
    if (isPicture(path)) {
        Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Theme.space.x16)) { Picture(path, folderName(path)) }
        return
    }
    val answer = rememberAnswer<FileText>(key, path, refreshTick, connected = connected) { hubs.file(key, path) }
    val file = answer?.value?.takeIf { it.path == path }
    when (val body = file?.body) {
        null -> if (answer?.problem != null) {
            Problem(answer.problem, rail = Theme.space.x16)
        } else {
            Loading(stringResource(R.string.reading_file), rail = Theme.space.x16)
        }
        is FileBody.Text -> TextOf(path, body.text, line)
        else -> LargerFile(path, file.size, line)
    }
}

/** A file the hub does not give as text, for its size or for what it is: fetched whole, a large one only when asked for. */
@Composable
private fun LargerFile(path: String, size: ULong, line: Int?) {
    var asked by rememberSaveable(path) { mutableStateOf(false) }
    val name = folderName(path)
    val files = LocalFilesOf.current
    when {
        files == null || size > TRANSFER_BYTES -> EmptyState(stringResource(R.string.file_beyond))
        asked || size <= UNASKED_BYTES -> WholeFile(MessageFile(name, path, picture = false, size), files, line, anew = true)
        else -> EmptyState(name) {
            val weighs = Formatter.formatShortFileSize(LocalContext.current, size.toLong())
            PillButton(stringResource(R.string.file_too_large, weighs), { asked = true }, small = true)
        }
    }
}

/** The text of the file at [path]: Markdown laid out unless a [line] of it was looked for, everything else as it is written. */
@Composable
fun TextOf(path: String, text: String, line: Int?) {
    if (line == null && path.substringAfterLast('.', "").lowercase() in setOf("md", "markdown")) {
        Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Theme.space.x16)) {
            Selectable { MarkdownText(text) }
        }
    } else {
        SourceLines(text, line)
    }
}

/** A text file with its line numbers, long lines wrapped; [line] stands on a fill and is scrolled to. */
@Composable
private fun SourceLines(text: String, line: Int?) {
    val lines = remember(text) { text.removeSuffix("\n").lines() }
    val list = rememberLazyListState()
    LaunchedEffect(line, lines) { if (line != null) list.scrollToItem((line - 4).coerceIn(0, lines.lastIndex)) }
    val digits = lines.size.toString().length
    SelectionContainer {
        LazyColumn(Modifier.fillMaxSize(), state = list) {
            itemsIndexed(lines) { index, content ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(if (index + 1 == line) Theme.colors.accentSoft else Color.Transparent)
                        .padding(horizontal = Theme.space.x12),
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
                ) {
                    DisableSelection {
                        Text(
                            (index + 1).toString().padStart(digits),
                            style = Theme.type.terminal,
                            color = Theme.colors.tertiary,
                            textAlign = TextAlign.End,
                        )
                    }
                    LinkText(linked(AnnotatedString(content)), Modifier.weight(1f), style = Theme.type.terminal)
                }
            }
        }
    }
}
