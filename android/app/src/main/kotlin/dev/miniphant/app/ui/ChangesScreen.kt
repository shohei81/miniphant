package dev.miniphant.app.ui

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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import dev.miniphant.app.R
import dev.miniphant.app.SentFiles
import dev.miniphant.app.SessionKey
import dev.miniphant.app.diffChoices
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Changes
import uniffi.mphant_ffi.FileDiff
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.LineKind

/** How often the changes on show are asked again. */
private const val REFRESH_MILLIS = 5000L

/** The width of a line number's column in a diff. */
private val NUMBER = 34.dp
private val MARK = 16.dp

/** What changed in a session's folder as a page. */
@Composable
fun ChangesScreen(hubs: HubRepository, sent: SentFiles, session: SessionOf, onBack: () -> Unit) {
    var refreshTick by rememberSaveable { mutableIntStateOf(0) }
    // A file that is read whole, over its changes.
    var opened by rememberSaveable { mutableStateOf<String?>(null) }
    opened?.let { path ->
        FilePage(hubs, sent, session, path, onBack = { opened = null })
        return
    }
    Page(
        top = {
            DetailBar(
                stringResource(R.string.changes),
                onBack,
                second = listOfNotNull(session.name, session.known?.branch).joinToString(" · "),
            ) { IconAction(R.drawable.ic_refresh_cw, stringResource(R.string.refresh), onClick = { refreshTick++ }) }
        },
    ) { padding ->
        DiffPane(hubs, session.key, session.machine.connected, refreshTick, onOpen = { opened = it }, Modifier.fillMaxSize().padding(padding))
    }
}

/** A select of the working tree or a turn, the total counts, then each file's unified diff. */
@Composable
private fun DiffPane(hubs: HubRepository, key: SessionKey, connected: Boolean, refreshTick: Int, onOpen: (String) -> Unit, modifier: Modifier) {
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
            Box {
                Chip(title(shown), selected = true, onClick = { choosing = true }, icon = R.drawable.ic_history, trailing = R.drawable.ic_chevron_down)
                Menu(choosing, onDismiss = { choosing = false }) {
                    for (choice in choices) {
                        MenuItem(
                            title(choice),
                            onClick = {
                                choosing = false
                                turn = choice.turn?.toInt()
                            },
                            chosen = choice.turn?.toInt() == turn,
                        )
                    }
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
            files.isEmpty() -> EmptyState(stringResource(R.string.no_changes))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                files.forEachIndexed { index, file ->
                    val isFolded = file.path in folded
                    item(key = "head:${file.path}") {
                        if (index > 0) Line()
                        FileHeader(file, isFolded) {
                            folded = if (isFolded) folded - file.path else folded + file.path
                        }
                    }
                    if (!isFolded) diffBody(file, onOpen)
                }
            }
        }
    }
}

@Composable
private fun FileHeader(file: FileDiff, folded: Boolean, onToggle: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.field)
            .clickable(onClick = onToggle)
            .padding(horizontal = Theme.space.x16),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(iconOfFile(file.path)), null, Modifier.size(Theme.size.stepIcon), tint = Theme.colors.secondary)
        Text(
            file.oldPath?.let { "$it → ${file.path}" } ?: file.path,
            Modifier.weight(1f),
            style = Theme.type.code.copy(fontWeight = FontWeight.SemiBold),
            maxLines = 1,
            overflow = TextOverflow.StartEllipsis,
        )
        Counts(file.added.toInt(), file.removed.toInt())
        Icon(
            painterResource(if (folded) R.drawable.ic_chevron_right else R.drawable.ic_chevron_down),
            contentDescription = null,
            Modifier.size(Theme.size.smallIcon),
            tint = Theme.colors.tertiary,
        )
    }
}

/** A file's hunks: each header on a fill, then its lines with their numbers, mark and code. */
private fun androidx.compose.foundation.lazy.LazyListScope.diffBody(file: FileDiff, onOpen: (String) -> Unit) {
    if (file.binary) {
        item(key = "note:${file.path}") {
            Text(
                stringResource(R.string.binary_file),
                Modifier.padding(start = Theme.space.x16, bottom = Theme.space.x8),
                style = Theme.type.label,
                color = Theme.colors.secondary,
            )
        }
    } else {
        file.hunks.forEachIndexed { h, hunk ->
            item(key = "hunk:${file.path}:$h") {
                DiffRow("", "", "", hunk.header, Theme.colors.fill, Theme.colors.tertiary, Theme.colors.tertiary)
            }
            items(hunk.lines.size, key = { "line:${file.path}:$h:$it" }) { i ->
                val line = hunk.lines[i]
                val (mark, markColour, fill) = when (line.kind) {
                    LineKind.ADDED -> Triple("+", Theme.colors.added, Theme.colors.addedLine)
                    LineKind.REMOVED -> Triple("−", Theme.colors.removed, Theme.colors.removedLine)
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
        if (file.tooLarge) {
            item(key = "more:${file.path}") {
                PillButton(
                    stringResource(R.string.diff_too_large),
                    { onOpen(file.path) },
                    Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                    small = true,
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
