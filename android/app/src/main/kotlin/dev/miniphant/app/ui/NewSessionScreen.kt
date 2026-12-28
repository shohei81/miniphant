package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.Picked
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.Start
import dev.miniphant.app.Starts
import dev.miniphant.app.folderName
import dev.miniphant.app.foldersFor
import dev.miniphant.app.inRepo
import dev.miniphant.app.lacks
import dev.miniphant.app.longPath
import dev.miniphant.app.modelsFor
import dev.miniphant.app.ownEffort
import dev.miniphant.app.parentFolder
import dev.miniphant.app.ready
import dev.miniphant.app.reconnects
import dev.miniphant.app.runs
import dev.miniphant.app.shortPath
import dev.miniphant.app.terminal.TerminalView
import dev.miniphant.app.typedPath
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Folders
import uniffi.mphant_ffi.Harness
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.KnownFolder
import uniffi.mphant_ffi.NewSession
import uniffi.mphant_ffi.NewWorktree
import uniffi.mphant_ffi.SetUpStep
import uniffi.mphant_ffi.StartOptions
import uniffi.mphant_ffi.Viewport
import uniffi.mphant_ffi.effortTitle
import uniffi.mphant_ffi.unseenSize

/** How many of the machine's folders are listed before anything is looked for. */
private const val FOLDERS_SHOWN = 6

/** How much of the window's height a new terminal gets: about what the session's screen leaves for it. */
private const val TERMINAL_SHARE = 0.75f

/** How many folders a search lists. */
private const val FOLDERS_FOUND = 50

/** More models than this are looked through in a sheet, and how much of the height it takes. */
private const val MODELS_IN_MENU = 12
private const val MODELS_SHARE = 0.7f

/** How long to wait before the machine is asked again for what it is still finding out. */
private const val MORE_MILLIS = 1_000L

/** The same while it looks for folders. */
private const val FINDS_MILLIS = 200L

/** Starts a session: in which folder, which agent, model and effort, and on which machine; at first on [on] and in [at], where the user came from one. */
@Composable
fun NewSessionScreen(
    hubs: HubRepository,
    habits: Habits,
    machines: List<MachineState>,
    on: String?,
    at: String?,
    onOpened: (SessionKey) -> Unit,
    /** An agent is installed or signed in to in this session, which ends with that. */
    onSetUp: (SessionKey) -> Unit,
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
            while (true) {
                val known = hubs.startOptions(machine.id)
                options = known
                if (!known.more) break
                delay(MORE_MILLIS)
            }
        } catch (e: HubException) {
            problem = e.message
        }
    }
    val known = options
    var chosenFolder by rememberSaveable(machine?.id) { mutableStateOf(at.takeIf { machine?.id == on }) }
    val folder = chosenFolder
        ?: habits.folder.value?.let { if (known != null) longPath(it, known.home) else it }
        ?: known?.folders?.firstOrNull { it.usedAt != null }?.path
    var query by rememberSaveable { mutableStateOf("") }
    var browsing by rememberSaveable { mutableStateOf<String?>(null) }
    // The repository that was chosen by browsing: it may not be among the machine's own folders.
    var browsed by rememberSaveable(machine?.id) { mutableStateOf<String?>(null) }
    var picked by rememberSaveable(stateSaver = pickedSaver) { mutableStateOf(Picked()) }
    var lacking by remember { mutableStateOf<Harness?>(null) }
    var ownTree by rememberSaveable { mutableStateOf(false) }
    var branch by rememberSaveable { mutableStateOf("") }

    val from = browsing
    if (machine != null && from != null) {
        BrowseFolders(
            hubs,
            machine.id,
            known?.home.orEmpty(),
            from,
            onPath = { browsing = it },
            onUse = { path, repo ->
                chosenFolder = path
                browsed = path.takeIf { repo }
                query = ""
                browsing = null
            },
            onBack = { browsing = null },
        )
        return
    }

    val typed = typedPath(query)
    var found by remember(machine?.id) { mutableStateOf(emptyList<KnownFolder>()) }
    var looks by remember(machine?.id) { mutableStateOf(false) }
    LaunchedEffect(machine?.id, query.trim()) {
        val words = query.trim()
        if (machine == null || words.isEmpty() || typed != null) {
            found = emptyList()
            looks = false
            return@LaunchedEffect
        }
        looks = true
        try {
            while (looks) {
                val answer = hubs.findFolders(machine.id, words)
                found = answer.folders
                looks = answer.more
                if (looks) delay(FINDS_MILLIS)
            }
        } catch (_: HubException) {
            // An older machine: what it knows is all there is.
            found = emptyList()
            looks = false
        }
    }
    val cwd = typed ?: folder
    val place = if (machine != null && known != null && cwd != null) Starts.placeOf(machine.id, longPath(cwd, known.home)) else null
    val starts by habits.starts.flow.collectAsStateWithLifecycle()
    val start = remember(starts, picked, place, known) { starts.next(picked, place, known?.harnesses.orEmpty()) }
    val repo = known != null && cwd != null && longPath(cwd, known.home).let { it == browsed || inRepo(it, known.folders) }
    // Chosen for a folder, not for whatever is chosen after one that has no repository.
    LaunchedEffect(repo, known != null) { if (known != null && !repo) ownTree = false }
    val viewport = rememberViewport()
    fun start() {
        val where = cwd ?: return
        val id = machine?.id ?: return
        commands.send {
            val opened = hubs.newSession(
                id,
                NewSession(
                    where,
                    start.agent.ifEmpty { null },
                    start.model,
                    start.effort,
                    viewport = viewport(start.agent.ifEmpty { null }),
                    vim = habits.vim.value,
                    worktree = if (repo && ownTree) NewWorktree(branch.trim().ifEmpty { null }) else null,
                ),
            )
            if (place != null) habits.starts.value = habits.starts.value.after(place, start)
            onOpened(SessionKey(id, opened))
        }
    }

    Page(
        top = { DetailBar(stringResource(R.string.new_session), onBack, backIcon = R.drawable.ic_x) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        if (machine == null) {
            // One that is on its way is here in a moment.
            if (machines.any { it.reconnects && !it.readOnly }) {
                Loading(stringResource(R.string.machine_connecting), Modifier.padding(padding))
            } else {
                EmptyState(stringResource(if (machines.any { it.readOnly }) R.string.read_only else R.string.machines_off), Modifier.padding(padding))
            }
            return@Page
        }
        Column(Modifier.fillMaxSize().padding(padding)) {
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x16),
            ) {
                if (known == null) {
                    problem?.let { Problem(it) } ?: Loading(stringResource(R.string.new_session_reading))
                    return@Column
                }
                Column {
                    SearchField(query, { query = it }, stringResource(R.string.new_session_search))
                    FolderCard(machine, known, found, looks, query, typed, folder, browsed, onChoose = { chosenFolder = it.path; if (it.repo) browsed = it.path }, onBrowse = { browsing = it })
                }
                StartCard(
                    known,
                    start,
                    able,
                    machine,
                    onAgent = { if (it != start.agent) picked = Picked(it) },
                    onSetUp = { lacking = it },
                    // What is picked here holds whatever folder is chosen afterwards.
                    onModel = { picked = Picked(start.agent, it, start.effort.orEmpty()) },
                    onEffort = { picked = Picked(start.agent, start.model.orEmpty(), it) },
                    onMachine = { chosenMachine = it },
                    repo = repo,
                    ownTree = ownTree,
                    onOwnTree = { ownTree = it },
                    branch = branch,
                    onBranch = { branch = it },
                )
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

    val harness = lacking ?: return
    val step = harness.lacks ?: return
    val id = machine?.id ?: return
    val signs = step == SetUpStep.SIGN_IN
    Sheet(
        title = stringResource(if (signs) R.string.agent_sign_in_to else R.string.agent_install_named, harness.title),
        text = stringResource(R.string.agent_set_up_how, machine.name),
        onDismiss = { lacking = null },
        buttons = {
            PillButton(stringResource(R.string.cancel), onClick = { lacking = null }, Modifier.weight(1f))
            PillButton(
                stringResource(if (signs) R.string.agent_sign_in else R.string.agent_install),
                onClick = {
                    lacking = null
                    commands.send {
                        val opened = hubs.setUpAgent(id, harness.name, step, viewport(null))
                        // It is what the user is after once it can be used.
                        picked = Picked(harness.name)
                        onSetUp(SessionKey(id, opened))
                    }
                },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
        },
    )
}

/** Says how large the terminal of a session opened here is to be: that of an agent, which stands behind its conversation, as large as the hub needs it. */
@Composable
fun rememberViewport(): (agent: String?) -> Viewport {
    val context = LocalContext.current
    val window = LocalWindowInfo.current.containerSize
    val dark = Theme.colors.dark
    return remember(context, window, dark) {
        { agent ->
            val size = if (agent == null) TerminalView.sizeIn(context, window.width, (window.height * TERMINAL_SHARE).toInt(), null) else unseenSize(null)
            Viewport(size.cols, size.rows, dark)
        }
    }
}

private val pickedSaver = listSaver<Picked, String?>(save = { listOf(it.agent, it.model, it.effort) }, restore = { Picked(it[0], it[1], it[2]) })

/** The folders [query] finds, or those used last, with the one chosen among them; at the end the way to all others. */
@Composable
private fun FolderCard(
    machine: MachineState,
    known: StartOptions,
    /** What the machine found for [query], and whether it still [looks]. */
    discovered: List<KnownFolder>,
    looks: Boolean,
    query: String,
    typed: String?,
    chosen: String?,
    browsed: String?,
    onChoose: (KnownFolder) -> Unit,
    onBrowse: (String) -> Unit,
) {
    val searching = query.isNotBlank()
    val found = if (typed == null) foldersFor(query, known.folders, discovered).take(if (searching) FOLDERS_FOUND else FOLDERS_SHOWN) else emptyList()
    // A folder found by browsing may not be among the machine's own.
    val apart = chosen?.takeIf { !searching && found.none { folder -> folder.path == it } }
    SettingsGroup(label = null, Modifier.padding(top = Theme.space.x8)) {
        if (apart != null) {
            row { FolderCell(apart, known.home, null, apart == browsed || isRepo(machine, apart), onClick = {}) { EndIcon(R.drawable.ic_check, Theme.colors.accent, stringResource(R.string.chosen)) } }
        }
        for (folder in found) {
            row {
                FolderCell(folder.path, known.home, folder.usedAt, folder.repo || isRepo(machine, folder.path), onClick = { onChoose(folder) }) {
                    if (folder.path == chosen) EndIcon(R.drawable.ic_check, Theme.colors.accent, stringResource(R.string.chosen))
                }
            }
        }
        if (searching && !looks && found.isEmpty() && typed == null) {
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

/**
 * Which agent runs, with which model and effort, for a folder in a [repo]
 * whether in a working tree of its own and on which branch, and on which of
 * the [able] machines: a row each.
 */
@Composable
private fun StartCard(
    options: StartOptions,
    start: Start,
    able: List<MachineState>,
    machine: MachineState,
    onAgent: (String) -> Unit,
    onSetUp: (Harness) -> Unit,
    /** Empty for the agent's own. */
    onModel: (String) -> Unit,
    onEffort: (String) -> Unit,
    onMachine: (String) -> Unit,
    repo: Boolean,
    ownTree: Boolean,
    onOwnTree: (Boolean) -> Unit,
    branch: String,
    onBranch: (String) -> Unit,
) {
    val harness = options.harnesses.find { it.name == start.agent }
    val shell = stringResource(R.string.shell)
    val default = stringResource(R.string.default_choice)
    SettingsGroup(label = null, footer = if (repo && ownTree) stringResource(R.string.own_tree_hint) else null) {
        row {
            SelectRow(
                stringResource(R.string.new_session_agent),
                harness?.title ?: shell,
                R.drawable.ic_bot,
                mark = { AgentMark(harness?.name) },
                wide = true,
            ) { close ->
                for (other in options.harnesses) {
                    val lacks = other.lacks
                    MenuItem(
                        other.title,
                        onClick = {
                            close()
                            if (lacks == null) onAgent(other.name) else onSetUp(other)
                        },
                        enabled = other.ready || lacks != null,
                        chosen = other.name == start.agent,
                        quiet = !other.ready,
                        note = if (other.ready) null else stringResource(if (other.installed) R.string.agent_sign_in else R.string.agent_install),
                        leading = { AgentMark(other.name, size = Theme.size.rowIcon, tint = if (other.ready) Theme.colors.secondary else Theme.colors.tertiary) },
                    )
                }
                MenuItem(
                    shell,
                    onClick = {
                        close()
                        onAgent("")
                    },
                    chosen = start.agent.isEmpty(),
                    leading = { AgentMark(null, size = Theme.size.rowIcon) },
                )
            }
        }
        if (harness != null) {
            val own = harness.defaultModel?.let { id -> harness.models.find { it.id == id }?.title ?: id }
            val label = @Composable { stringResource(R.string.new_session_model) }
            when {
                harness.models.isNotEmpty() -> row {
                    ModelRow(label(), harness, start.model, own, onModel)
                }
                options.more -> row { SettingsRow(label(), icon = R.drawable.ic_sliders_horizontal, second = stringResource(R.string.new_session_models_reading)) { Spinner() } }
                harness.detail != null -> row { SettingsRow(label(), icon = R.drawable.ic_sliders_horizontal, second = harness.detail) }
            }
            val model = harness.runs(start.model)
            if (model != null && model.efforts.isNotEmpty()) {
                row {
                    val ownEffort = harness.ownEffort(model)
                    SelectRow(
                        stringResource(R.string.new_session_effort),
                        (start.effort ?: ownEffort)?.let(::effortTitle) ?: default,
                        R.drawable.ic_gauge,
                        wide = true,
                    ) { close ->
                        val pick = { effort: String ->
                            close()
                            onEffort(effort)
                        }
                        MenuItem(default, onClick = { pick("") }, chosen = start.effort == null, note = ownEffort?.let(::effortTitle))
                        for (effort in model.efforts) MenuItem(effortTitle(effort), onClick = { pick(effort) }, chosen = effort == start.effort)
                    }
                }
            }
        }
        if (repo) {
            row { SwitchRow(stringResource(R.string.own_tree), ownTree, onOwnTree, icon = R.drawable.ic_git_branch) }
            if (ownTree) {
                row {
                    Field(
                        branch,
                        onBranch,
                        stringResource(R.string.own_tree_branch),
                        Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x8, bottom = Theme.space.x12),
                        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false),
                    )
                }
            }
        }
        if (able.size > 1) {
            row {
                SelectRow(stringResource(R.string.machine), machine.name, R.drawable.ic_server, wide = true) { close ->
                    for (other in able) {
                        MenuItem(
                            other.name,
                            onClick = {
                                close()
                                onMachine(other.id)
                            },
                            icon = other.icon,
                            chosen = other.id == machine.id,
                        )
                    }
                }
            }
        }
    }
}

/** The model [chosen], null for the agent's [own]. More than a menu holds are looked through in a sheet. */
@Composable
private fun ModelRow(label: String, harness: Harness, chosen: String?, own: String?, onModel: (String) -> Unit) {
    val default = stringResource(R.string.default_choice)
    val value = chosen?.let { id -> harness.models.find { it.id == id }?.title } ?: own ?: default
    if (harness.models.size <= MODELS_IN_MENU) {
        SelectRow(label, value, R.drawable.ic_sliders_horizontal, wide = true) { close ->
            val pick = { model: String ->
                close()
                onModel(model)
            }
            MenuItem(default, onClick = { pick("") }, chosen = chosen == null, note = own)
            for (model in harness.models) MenuItem(model.title, onClick = { pick(model.id) }, second = model.detail, chosen = model.id == chosen)
        }
        return
    }
    var open by remember { mutableStateOf(false) }
    SettingsRow(label, icon = R.drawable.ic_sliders_horizontal, onClick = { open = true }) { Selected(value) }
    if (!open) return
    var query by remember { mutableStateOf("") }
    val found = remember(query, harness.models) { modelsFor(query, harness.models) }
    val pick = { model: String ->
        open = false
        onModel(model)
    }
    LowerSheet(onDismiss = { open = false }) {
        SheetTitle(label)
        SearchField(query, { query = it }, stringResource(R.string.search), Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8))
        // As tall with a few as with all, so that the field stays where it is.
        Box(Modifier.fillMaxHeight(MODELS_SHARE).padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x16)) {
            val whole = query.isBlank()
            if (whole || found.isNotEmpty()) {
                CardOf {
                    LazyColumn {
                        if (whole) item { ChoiceRow(default, chosen == null, { pick("") }, second = own) }
                        itemsIndexed(found, key = { _, model -> model.id }) { index, model ->
                            Column {
                                if (whole || index > 0) Line(Modifier.padding(start = Theme.space.x16))
                                ChoiceRow(model.title, model.id == chosen, { pick(model.id) }, second = model.detail)
                            }
                        }
                    }
                }
            } else {
                Note(stringResource(R.string.search_none), rail = Theme.size.none)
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
    onUse: (path: String, repo: Boolean) -> Unit,
    onBack: () -> Unit,
) {
    BackHandler(onBack = onBack)
    var listed by remember { mutableStateOf<Folders?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    // Only the folder above says that one is a repository.
    var repo by rememberSaveable { mutableStateOf<String?>(null) }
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
                                onClick = {
                                    val into = if (here == "/") "/${entry.name}" else "$here/${entry.name}"
                                    if (entry.repo) repo = into
                                    onPath(into)
                                },
                            )
                        }
                        if (shown.truncated) item { Note(stringResource(R.string.browse_more)) }
                    }
                }
            }
            BottomButton(stringResource(R.string.browse_use), enabled = shown != null && problem == null) { onUse(here, here == repo) }
        }
    }
}
