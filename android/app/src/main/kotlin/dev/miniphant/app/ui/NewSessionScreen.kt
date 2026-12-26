package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.folderName
import dev.miniphant.app.foldersFor
import dev.miniphant.app.parentFolder
import dev.miniphant.app.shortPath
import dev.miniphant.app.terminal.TerminalView
import dev.miniphant.app.typedPath
import uniffi.mphant_ffi.Folders
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.StartOptions
import uniffi.mphant_ffi.Viewport

/** How many of the machine's folders are listed before anything is looked for. */
private const val FOLDERS_SHOWN = 6

/** How much of the window's height a new terminal gets: about what the session's screen leaves for it. */
private const val TERMINAL_SHARE = 0.75f

/** How many folders a search lists. */
private const val FOLDERS_FOUND = 50

/** More machines than this are chosen from a menu. */
private const val MACHINES_BESIDE = 3

/** Starts a session: on which machine, what runs in it, and in which folder; at first on [on] and in [at], where the user came from one. */
@Composable
fun NewSessionScreen(
    hubs: HubRepository,
    habits: Habits,
    machines: List<MachineState>,
    on: String?,
    at: String?,
    onOpened: (SessionKey) -> Unit,
    onBack: () -> Unit,
) {
    val able = machines.filter { it.controllable }
    var chosenMachine by rememberSaveable { mutableStateOf(on) }
    val machine = able.find { it.id == chosenMachine } ?: able.firstOrNull()
    val commands = rememberCommands()

    var options by remember(machine?.id) { mutableStateOf<StartOptions?>(null) }
    var problem by remember(machine?.id) { mutableStateOf<String?>(null) }
    LaunchedEffect(machine?.id) {
        if (machine == null) return@LaunchedEffect
        try {
            options = hubs.startOptions(machine.id)
        } catch (e: HubException) {
            problem = e.message
        }
    }
    val known = options
    val harnesses = known?.harnesses.orEmpty().filter { it.installed }
    // Empty is a shell; null until chosen, when it is the default or what was started last.
    var chosenAgent by rememberSaveable { mutableStateOf<String?>(null) }
    val agent = (chosenAgent ?: habits.agent.value ?: habits.lastAgent.value)?.takeIf { it.isEmpty() || harnesses.any { h -> h.name == it } }
        ?: harnesses.firstOrNull()?.name.orEmpty()
    var chosenFolder by rememberSaveable(machine?.id) { mutableStateOf(at.takeIf { machine?.id == on }) }
    val folder = chosenFolder
        ?: habits.folder.value?.let { if (known != null && it.startsWith("~")) known.home + it.drop(1) else it }
        ?: known?.folders?.firstOrNull { it.usedAt != null }?.path
    var query by rememberSaveable { mutableStateOf("") }
    var browsing by rememberSaveable { mutableStateOf<String?>(null) }

    val from = browsing
    if (machine != null && from != null) {
        BrowseFolders(
            hubs,
            machine.id,
            known?.home.orEmpty(),
            from,
            onPath = { browsing = it },
            onUse = {
                chosenFolder = it
                query = ""
                browsing = null
            },
            onBack = { browsing = null },
        )
        return
    }

    val typed = typedPath(query)
    val cwd = typed ?: folder
    val context = LocalContext.current
    val window = LocalWindowInfo.current.containerSize
    val dark = Theme.colors.dark
    fun start() {
        val where = cwd ?: return
        val id = machine?.id ?: return
        commands.send {
            val size = TerminalView.sizeIn(context, window.width, (window.height * TERMINAL_SHARE).toInt(), null)
            val opened = hubs.newSession(id, where, agent.ifEmpty { null }, Viewport(size.cols, size.rows, dark), habits.vim.value)
            habits.lastAgent.value = agent
            onOpened(SessionKey(id, opened))
        }
    }

    Page(
        top = { DetailBar(stringResource(R.string.new_session), onBack, backIcon = R.drawable.ic_x) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        if (machine == null) {
            EmptyState(stringResource(R.string.no_control), Modifier.padding(padding))
            return@Page
        }
        Column(Modifier.fillMaxSize().padding(padding)) {
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x18),
            ) {
                if (able.size in 2..MACHINES_BESIDE) {
                    Segments(able, machine, { chosenMachine = it.id }) { it.name }
                } else if (able.size > MACHINES_BESIDE) {
                    CardOf {
                        SelectRow(stringResource(R.string.machine), machine.name, machine.icon) { close ->
                            for (other in able) {
                                MenuItem(
                                    other.name,
                                    onClick = {
                                        close()
                                        chosenMachine = other.id
                                    },
                                    icon = other.icon,
                                    chosen = other.id == machine.id,
                                )
                            }
                        }
                    }
                }
                if (known == null) {
                    problem?.let { Problem(it) } ?: Loading(stringResource(R.string.new_session_reading))
                    return@Column
                }
                Column {
                    SectionHeader(stringResource(R.string.new_session_agent))
                    AgentCards(harnesses.map { it.name to it.title } + ("" to stringResource(R.string.shell)), agent) { chosenAgent = it }
                }
                Column {
                    SectionHeader(stringResource(R.string.new_session_folder))
                    SearchField(query, { query = it }, stringResource(R.string.new_session_search))
                    FolderCard(machine, known, query, typed, folder, onChoose = { chosenFolder = it }, onBrowse = { browsing = it })
                }
            }
            if (commands.busy) {
                Box(Modifier.heightIn(min = Theme.size.topBar + Theme.space.x8), contentAlignment = Alignment.CenterStart) {
                    Loading(stringResource(R.string.new_session_opening))
                }
            } else {
                BottomButton(
                    if (cwd == null) stringResource(R.string.new_session_choose) else stringResource(R.string.start_in, folderName(shortPath(cwd, known?.home.orEmpty()))),
                    enabled = cwd != null && known != null,
                    onClick = ::start,
                )
            }
        }
    }
}

/** The folders [query] finds, or those used last, with the one chosen among them; at the end the way to all others. */
@Composable
private fun FolderCard(
    machine: MachineState,
    known: StartOptions,
    query: String,
    typed: String?,
    chosen: String?,
    onChoose: (String) -> Unit,
    onBrowse: (String) -> Unit,
) {
    val searching = query.isNotBlank()
    val found = if (typed == null) foldersFor(query, known.folders).take(if (searching) FOLDERS_FOUND else FOLDERS_SHOWN) else emptyList()
    // A folder found by browsing may not be among the machine's own.
    val apart = chosen?.takeIf { !searching && found.none { folder -> folder.path == it } }
    SettingsGroup(label = null, Modifier.padding(top = Theme.space.x8)) {
        if (apart != null) {
            row { FolderCell(apart, known.home, null, isRepo(machine, apart), onClick = {}) { EndIcon(R.drawable.ic_check, Theme.colors.accent) } }
        }
        for (folder in found) {
            row {
                FolderCell(folder.path, known.home, folder.usedAt, isRepo(machine, folder.path), onClick = { onChoose(folder.path) }) {
                    if (folder.path == chosen) EndIcon(R.drawable.ic_check, Theme.colors.accent)
                }
            }
        }
        if (searching && found.isEmpty() && typed == null) {
            row { SettingsRow(stringResource(R.string.new_session_no_folder), icon = R.drawable.ic_search) }
        }
        row {
            SettingsRow(
                if (typed == null) stringResource(R.string.new_session_browse) else stringResource(R.string.new_session_browse_this, typed),
                icon = R.drawable.ic_folder_search,
                onClick = { onBrowse(typed ?: chosen ?: "~") },
            )
        }
    }
}

/** What can run in a session, two cards a row; exactly one is chosen. */
@Composable
private fun AgentCards(agents: List<Pair<String, String>>, chosen: String, onChoose: (String) -> Unit) {
    val haptics = LocalHapticFeedback.current
    Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        for (pair in agents.chunked(2)) {
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                for ((name, title) in pair) {
                    val selected = name == chosen
                    Row(
                        Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .heightIn(min = Theme.size.row)
                            .clip(FieldShape)
                            .background(Theme.colors.card)
                            .border(
                                if (selected) Theme.size.chosenLine else Theme.size.line,
                                if (selected) Theme.colors.accent else Theme.colors.line,
                                FieldShape,
                            )
                            .selectable(selected, role = Role.RadioButton) {
                                haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                                onChoose(name)
                            }
                            .padding(horizontal = Theme.space.x14, vertical = Theme.space.x8),
                        horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val tint = if (selected) Theme.colors.ink else Theme.colors.secondary
                        AgentMark(name.ifEmpty { null }, size = Theme.size.rowIcon, tint = tint)
                        Text(
                            title,
                            style = if (selected) Theme.type.step.copy(fontWeight = FontWeight.Medium) else Theme.type.step,
                            color = tint,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (pair.size == 1) Box(Modifier.weight(1f))
            }
        }
    }
}

/** The folders of a machine, one level at a time from [path], to choose one. */
@Composable
private fun BrowseFolders(
    hubs: HubRepository,
    machineId: String,
    home: String,
    path: String,
    onPath: (String) -> Unit,
    onUse: (String) -> Unit,
    onBack: () -> Unit,
) {
    BackHandler(onBack = onBack)
    var listed by remember { mutableStateOf<Folders?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(path) {
        problem = null
        try {
            listed = hubs.folders(machineId, path)
        } catch (e: HubException) {
            problem = e.message
        }
    }
    // What was typed may start with `~`; the hub says where that is.
    val shown = listed
    val here = shown?.path ?: path
    Page(top = { DetailBar(stringResource(R.string.browse_title), onBack, second = shortPath(here, home)) }) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            LazyColumn(Modifier.weight(1f)) {
                val up = parentFolder(here)
                if (up != null) {
                    item(key = "..") { SettingsRow(stringResource(R.string.browse_up), icon = R.drawable.ic_arrow_up, onClick = { onPath(up) }) {} }
                }
                val refusal = problem
                when {
                    refusal != null -> item { Problem(refusal) }
                    shown == null -> item { Loading(stringResource(R.string.reading_folder)) }
                    shown.folders.isEmpty() -> item { Note(stringResource(R.string.browse_empty)) }
                    else -> {
                        items(shown.folders, key = { it.name }) { entry ->
                            SettingsRow(
                                entry.name,
                                icon = if (entry.repo) R.drawable.ic_folder_git_2 else R.drawable.ic_folder,
                                onClick = { onPath(if (here == "/") "/${entry.name}" else "$here/${entry.name}") },
                            )
                        }
                        if (shown.truncated) item { Note(stringResource(R.string.browse_more)) }
                    }
                }
            }
            BottomButton(stringResource(R.string.browse_use), enabled = shown != null && problem == null) { onUse(here) }
        }
    }
}
