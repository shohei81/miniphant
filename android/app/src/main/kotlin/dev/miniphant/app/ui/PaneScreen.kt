package dev.miniphant.app.ui

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.describeStatus
import dev.miniphant.app.diffChoices
import dev.miniphant.app.name
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Changes
import uniffi.mphant_ffi.FileBody
import uniffi.mphant_ffi.FileDiff
import uniffi.mphant_ffi.FileKind
import uniffi.mphant_ffi.FileText
import uniffi.mphant_ffi.Folder
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.LineKind
import uniffi.mphant_ffi.Status

/** How often the changes on show are asked again. */
private const val REFRESH_MILLIS = 5000L

/** The width of a line number's column in a diff. */
private val NUMBER = 34.dp
private val MARK = 16.dp

private enum class PaneTab(@param:StringRes val label: Int) {
    Terminal(R.string.session_terminal),
    Files(R.string.pane_files),
    Diff(R.string.pane_diff),
}

/** A session's terminal, its working folder and what changed there, under three tabs. */
@Composable
fun PaneScreen(hubs: HubRepository, machine: MachineState?, key: SessionKey, startsOnDiff: Boolean, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val session = machine.sessions.find { it.id == key.sessionId }
    var tab by rememberSaveable { mutableStateOf(if (startsOnDiff) PaneTab.Diff else PaneTab.Terminal) }
    val commands = rememberCommands()
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)
    var prompt by rememberSaveable(key) { mutableStateOf("") }
    var refreshTick by rememberSaveable(key) { mutableStateOf(0) }
    val connected = machine.status is Status.Connected
    val protocolKnown = machine.snapshot != null

    Page(
        top = {
            Column {
                DetailBar(
                    title = session?.name ?: machine.name,
                    onBack = onBack,
                    second = listOfNotNull(session?.agent, machine.name).joinToString(" · "),
                    actions = {
                        if (tab != PaneTab.Terminal) {
                            IconAction(
                                R.drawable.ic_refresh,
                                stringResource(R.string.refresh),
                                onClick = { refreshTick++ },
                            )
                        }
                    },
                )
                Tabs(
                    PaneTab.entries,
                    selected = tab,
                    onSelect = { tab = it },
                    Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8),
                ) { stringResource(it.label) }
                Line()
            }
        },
        commands = commands,
        keyboard = true,
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when {
            tab == PaneTab.Terminal -> SessionPane(hubs, machine, key, commands, search, prompt, { prompt = it }, modifier)
            !connected -> Loading(machine.describeStatus(LocalResources.current), modifier)
            !protocolKnown -> Loading(stringResource(R.string.reading_changes), modifier)
            !machine.showsFiles -> EmptyState(stringResource(R.string.files_need_update), modifier)
            tab == PaneTab.Files -> FilesPane(hubs, key, connected, session?.cwd, refreshTick, modifier)
            else -> DiffPane(hubs, key, connected, refreshTick, modifier)
        }
    }
}

// ---------------------------------------------------------------- files

/** The working folder as a list, the path as a breadcrumb above it; a file opens in a monospace preview. */
@Composable
private fun FilesPane(
    hubs: HubRepository,
    key: SessionKey,
    connected: Boolean,
    cwd: String?,
    refreshTick: Int,
    modifier: Modifier,
) {
    var trail by rememberSaveable(key) { mutableStateOf(listOf<String>()) }
    var opened by rememberSaveable(key) { mutableStateOf<String?>(null) }
    val path = (trail + listOfNotNull(opened)).joinToString("/")
    var folder by remember(key) { mutableStateOf<Folder?>(null) }
    var file by remember(key) { mutableStateOf<FileText?>(null) }
    var problem by remember(key) { mutableStateOf<String?>(null) }
    LaunchedEffect(key, path, connected, cwd, refreshTick) {
        if (!connected) return@LaunchedEffect
        problem = null
        try {
            if (opened != null) file = hubs.file(key, path) else folder = hubs.folder(key, path)
        } catch (e: HubException) {
            problem = e.message
        }
    }
    BackHandler(enabled = opened != null || trail.isNotEmpty()) {
        if (opened != null) opened = null else trail = trail.dropLast(1)
    }
    val root = cwd?.trimEnd('/')?.substringAfterLast('/')?.ifEmpty { null } ?: stringResource(R.string.pane_files)
    val steps = listOf(root) + trail + listOfNotNull(opened)
    Column(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = Theme.space.x16, vertical = Theme.space.x10),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
        ) {
            steps.forEachIndexed { index, step ->
                if (index > 0) Text("/", style = Theme.type.second, color = Theme.colors.tertiary)
                val last = index == steps.lastIndex
                Text(
                    step,
                    Modifier.clickable(enabled = !last) {
                        opened = null
                        trail = trail.take(index)
                    },
                    style = Theme.type.second,
                    color = if (last) Theme.colors.ink else Theme.colors.secondary,
                    maxLines = 1,
                )
            }
        }
        Line()
        val shownFile = file?.takeIf { it.path == path }
        val shownFolder = folder?.takeIf { it.path == trail.joinToString("/") }
        when {
            problem != null -> Problem(problem.orEmpty(), rail = Theme.space.x16)
            opened != null -> when (val body = shownFile?.body) {
                null -> Loading(stringResource(R.string.reading_file), rail = Theme.space.x16)
                is FileBody.Text -> SelectionContainer {
                    Text(
                        body.text,
                        Modifier
                            .fillMaxSize()
                            .verticalScroll(rememberScrollState())
                            .horizontalScroll(rememberScrollState())
                            .padding(Theme.space.x16),
                        style = Theme.type.terminal,
                        softWrap = false,
                    )
                }
                is FileBody.TooLarge -> EmptyState(
                    stringResource(
                        R.string.file_too_large,
                        Formatter.formatShortFileSize(LocalContext.current, shownFile.size.toLong()),
                    ),
                )
                else -> EmptyState(stringResource(R.string.file_not_text))
            }
            shownFolder == null -> Loading(stringResource(R.string.reading_folder), rail = Theme.space.x16)
            shownFolder.entries.isEmpty() -> EmptyState(stringResource(R.string.folder_empty))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(shownFolder.entries, key = { it.name }) { entry ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = Theme.size.itemRow)
                            .clickable(enabled = entry.kind != FileKind.LINK) {
                                if (entry.kind == FileKind.FOLDER) trail = trail + entry.name else opened = entry.name
                            }
                            .padding(horizontal = Theme.space.x16),
                        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            entry.name,
                            Modifier.weight(1f),
                            style = Theme.type.body,
                            color = if (entry.kind == FileKind.LINK) Theme.colors.tertiary else Theme.colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                        )
                        when (entry.kind) {
                            FileKind.FOLDER -> Icon(
                                painterResource(R.drawable.ic_chevron_down),
                                contentDescription = null,
                                Modifier.size(Theme.size.smallIcon).rotate(-90f),
                                tint = Theme.colors.tertiary,
                            )
                            FileKind.FILE -> Text(
                                Formatter.formatShortFileSize(LocalContext.current, (entry.size ?: 0u).toLong()),
                                style = Theme.type.label,
                                color = Theme.colors.tertiary,
                            )
                            FileKind.LINK -> {}
                        }
                    }
                }
                if (shownFolder.truncated) {
                    item {
                        Text(
                            stringResource(R.string.more_files),
                            Modifier.padding(Theme.space.x16),
                            style = Theme.type.label,
                            color = Theme.colors.secondary,
                        )
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- diff

/** A select of the working tree or a turn, the total counts, then each file's unified diff. */
@Composable
private fun DiffPane(hubs: HubRepository, key: SessionKey, connected: Boolean, refreshTick: Int, modifier: Modifier) {
    var turn by rememberSaveable(key) { mutableStateOf<Int?>(null) }
    var changes by remember(key, turn) { mutableStateOf<Changes?>(null) }
    var problem by remember(key) { mutableStateOf<String?>(null) }
    var folded by rememberSaveable(key) { mutableStateOf(setOf<String>()) }
    var choosing by remember { mutableStateOf(false) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, turn, connected, refreshTick) {
        if (!connected) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    changes = hubs.changes(key, turn?.toUInt())
                    problem = null
                } catch (e: HubException) {
                    problem = e.message
                }
                delay(REFRESH_MILLIS)
            }
        }
    }
    val files = changes?.files.orEmpty()
    val choices = diffChoices(changes?.turns.orEmpty(), turn?.toUInt(), changes?.files?.size)
    @Composable
    fun title(choice: dev.miniphant.app.DiffChoice): String {
        val count = choice.files?.let { pluralStringResource(R.plurals.file_count, it, it) }
        return when {
            choice.turn == null && count != null -> stringResource(R.string.working_tree_files, count)
            choice.turn == null -> stringResource(R.string.working_tree)
            count != null -> stringResource(R.string.turn_files, choice.turn.toInt(), count)
            else -> stringResource(R.string.turn_working, choice.turn.toInt())
        }
    }
    Column(modifier) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val shown = choices.firstOrNull { it.turn?.toInt() == turn } ?: choices.first()
            Select(title(shown), expanded = choosing, onExpanded = { choosing = it }) {
                for (choice in choices) {
                    MenuItem(
                        title(choice),
                        onClick = {
                            choosing = false
                            turn = choice.turn?.toInt()
                        },
                    )
                }
            }
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.End) {
                if (files.isNotEmpty()) Counts(files.sumOf { it.added.toInt() }, files.sumOf { it.removed.toInt() })
            }
        }
        Line()
        when {
            problem != null -> Problem(problem.orEmpty(), rail = Theme.space.x16)
            changes == null -> Loading(stringResource(R.string.reading_changes), rail = Theme.space.x16)
            files.isEmpty() -> EmptyState(
                stringResource(if (turn == null) R.string.no_changes else R.string.turn_no_changes),
            )
            else -> LazyColumn(Modifier.fillMaxSize()) {
                files.forEachIndexed { index, file ->
                    val isFolded = file.path in folded
                    item(key = "head:${file.path}") {
                        if (index > 0) Line()
                        FileHeader(file, isFolded) {
                            folded = if (isFolded) folded - file.path else folded + file.path
                        }
                    }
                    if (!isFolded) diffBody(file)
                }
            }
        }
    }
}

/** `+N −N` in green and red: only inside the diff view. */
@Composable
private fun Counts(added: Int, removed: Int) {
    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
        Text("+$added", style = Theme.type.label, color = Theme.colors.diffAdded)
        Text("−$removed", style = Theme.type.label, color = Theme.colors.diffRemoved)
    }
}

@Composable
private fun FileHeader(file: FileDiff, folded: Boolean, onToggle: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clickable(onClick = onToggle)
            .padding(horizontal = Theme.space.x16),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            file.oldPath?.let { "$it → ${file.path}" } ?: file.path,
            Modifier.weight(1f),
            style = Theme.type.second.copy(fontWeight = FontWeight.Medium),
            maxLines = 1,
            overflow = TextOverflow.StartEllipsis,
        )
        Counts(file.added.toInt(), file.removed.toInt())
        Icon(
            painterResource(R.drawable.ic_chevron_down),
            contentDescription = null,
            Modifier.size(Theme.size.smallIcon).rotate(if (folded) -90f else 0f),
            tint = Theme.colors.tertiary,
        )
    }
}

/** A file's hunks: each header on a fill, then its lines with their numbers, mark and code. */
private fun androidx.compose.foundation.lazy.LazyListScope.diffBody(file: FileDiff) {
    when {
        file.binary || file.tooLarge -> item(key = "note:${file.path}") {
            Text(
                stringResource(if (file.binary) R.string.binary_file else R.string.diff_too_large),
                Modifier.padding(start = Theme.space.x16, bottom = Theme.space.x8),
                style = Theme.type.label,
                color = Theme.colors.secondary,
            )
        }
        else -> file.hunks.forEachIndexed { h, hunk ->
            item(key = "hunk:${file.path}:$h") {
                DiffRow("", "", "", hunk.header, Theme.colors.fill, Theme.colors.tertiary, Theme.colors.tertiary)
            }
            items(hunk.lines.size, key = { "line:${file.path}:$h:$it" }) { i ->
                val line = hunk.lines[i]
                val (mark, markColour, fill) = when (line.kind) {
                    LineKind.ADDED -> Triple("+", Theme.colors.diffAdded, Theme.colors.diffAddedLine)
                    LineKind.REMOVED -> Triple("−", Theme.colors.diffRemoved, Theme.colors.diffRemovedLine)
                    LineKind.KEPT -> Triple("", Theme.colors.ink, Color.Transparent)
                }
                DiffRow(
                    line.old?.toString().orEmpty(),
                    line.new?.toString().orEmpty(),
                    mark,
                    line.text,
                    fill,
                    markColour,
                    Theme.colors.ink,
                )
            }
        }
    }
}

@Composable
private fun DiffRow(old: String, new: String, mark: String, text: String, fill: Color, markColour: Color, ink: Color) {
    Row(
        Modifier.fillMaxWidth().background(fill).heightIn(min = 20.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val style = Theme.type.terminal
        Text(old, Modifier.width(NUMBER), style = style, color = Theme.colors.tertiary, textAlign = TextAlign.End)
        Text(new, Modifier.width(NUMBER), style = style, color = Theme.colors.tertiary, textAlign = TextAlign.End)
        Text(mark, Modifier.width(MARK), style = style, color = markColour, textAlign = TextAlign.Center)
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
            Text(text, style = style, color = ink, softWrap = false)
        }
    }
}
