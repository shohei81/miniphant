package dev.miniphant.app.ui

import android.net.Uri
import android.view.View
import android.widget.FrameLayout
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.Drafts
import dev.miniphant.app.HubRepository
import dev.miniphant.app.OpenPage
import dev.miniphant.app.PageAsks
import dev.miniphant.app.PagePlace
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.isPage
import dev.miniphant.app.openStore
import dev.miniphant.app.ownPort
import dev.miniphant.app.pagesIn
import dev.miniphant.app.place
import dev.miniphant.app.showsPages
import dev.miniphant.app.stepOut
import dev.miniphant.app.tooOldForPages
import dev.miniphant.app.withPage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Page as Served
import uniffi.mphant_ffi.PageLink
import uniffi.mphant_ffi.pageAddress
import uniffi.mphant_ffi.pageLink

/** From this size on a window has room for a page beside what led to it. */
private val BESIDE_WIDTH = 640.dp
private val BESIDE_HEIGHT = 480.dp

@Composable
fun rememberRoomBeside(): Boolean {
    val window = LocalWindowInfo.current.containerSize
    return with(LocalDensity.current) { window.width >= BESIDE_WIDTH.toPx() && window.height >= BESIDE_HEIGHT.toPx() }
}

// ---------------------------------------------------------------- the words that lead to a page

/**
 * Where what is written on a screen leads to pages of the session it belongs
 * to, whose files are in [folder]. With [named] what only names one leads there,
 * too, and not just a link to the machine itself, which leads nowhere else.
 */
class PageLinks(private val folder: String?, private val named: Boolean, private val onOpen: (PagePlace) -> Unit) {
    /** Where [text] leads as a whole. */
    fun of(text: String): PagePlace? = if (named || ownPort(text) != null) pageLink(text, folder)?.place else null

    /** The same for what is written as code. */
    fun ofCode(text: String): PagePlace? = if (isPage(text)) of(text) else null

    fun open(place: PagePlace) = onOpen(place)

    fun link(text: String, place: PagePlace, style: SpanStyle) = LinkAnnotation.Url(text, TextLinkStyles(style)) { onOpen(place) }

    /** Every place in [text] that leads to a page, [files] among them; and where. */
    fun among(text: String, files: Boolean): List<Pair<IntRange, PagePlace>> =
        pagesIn(text, files).mapNotNull { range -> of(text.substring(range))?.let { range to it } }

    /** The same, but whatever is over the screen goes away first: a page opens under it. */
    fun leaving(over: () -> Unit) = PageLinks(folder, named) {
        over()
        onOpen(it)
    }
}

val LocalPageLinks = staticCompositionLocalOf<PageLinks?> { null }

/** [content] is over a screen, in a window of its own, until [onDismiss]: so it goes when a page is opened from it. */
@Composable
fun OverPages(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    val links = LocalPageLinks.current
    CompositionLocalProvider(LocalPageLinks provides links?.leaving(onDismiss), content = content)
}

@Composable
fun linkStyle() = SpanStyle(color = Theme.colors.accent, textDecoration = TextDecoration.Underline)

/** [text] as it is, its addresses of the machine as links. */
@Composable
fun linked(text: AnnotatedString): AnnotatedString {
    val links = LocalPageLinks.current ?: return text
    val style = linkStyle()
    return remember(text, links, style) { linked(text, links, style, files = false) }
}

fun linked(text: AnnotatedString, links: PageLinks, style: SpanStyle, files: Boolean): AnnotatedString {
    // An address goes on behind the marks that say where a line may end.
    val shown = text.text
    val marked = shown.any(::isMark)
    val plain = if (marked) shown.filterNot(::isMark) else shown
    val found = links.among(plain, files)
    if (found.isEmpty()) return text
    val at = if (marked) shown.indices.filterNot { isMark(shown[it]) } else shown.indices.toList()
    return buildAnnotatedString {
        append(text)
        for ((range, place) in found) addLink(links.link(plain.substring(range), place, style), at[range.first], at[range.last] + 1)
    }
}

// ---------------------------------------------------------------- the page

/** What the page leads to outside of it. */
class PageWays(
    /** The conversation, with its field open. */
    val write: () -> Unit,
    /** The text of a file. */
    val source: (path: String) -> Unit,
    val close: () -> Unit,
)

/**
 * The page that is open, under a thin head. Its web view lives longer than
 * this, and is only put on show here. With [keyboard] it stays above it.
 */
@Composable
fun PageScreen(page: OpenPage, drafts: Drafts, session: SessionOf, ways: PageWays, keyboard: Boolean) {
    val place = page.place ?: return
    val machine = session.machine
    val resources = LocalResources.current
    val commands = rememberCommands()
    LifecycleStartEffect(page) {
        page.shown(true)
        onStopOrDispose { page.shown(false) }
    }
    val name = page.title ?: place.short
    val status = if (machine.connected) null else machine.describeStatus(resources)
    Page(
        top = {
            Column {
                DetailBar(name, ways.close, second = status ?: place.short.takeIf { it != name }, backIcon = R.drawable.ic_x) {
                    IconAction(R.drawable.ic_refresh_cw, stringResource(R.string.page_reload), page::reload)
                    if (session.known?.chat == true && session.writable) TellAction(page, drafts, session, place, commands, ways.write)
                    PageMenu(page, place, ways)
                }
                // Before the machine has answered there is nothing to measure.
                val asked = page.state == OpenPage.State.Loading && machine.connected && machine.showsPages
                Coming(if (asked && page.progress == 100) BEGUN else page.progress)
            }
        },
        commands = commands,
        keyboard = keyboard,
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            val web = page.web
            if (web != null) {
                val context = LocalContext.current
                val dark = Theme.colors.dark
                key(web) {
                    AndroidView(
                        factory = { FrameLayout(it) },
                        modifier = Modifier.fillMaxSize(),
                        onRelease = page::leave,
                        update = {
                            page.showIn(it, context, dark)
                            // Nor does a screen reader find what is not the page.
                            it.importantForAccessibility =
                                if (page.state == OpenPage.State.Shown) View.IMPORTANT_FOR_ACCESSIBILITY_AUTO else View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        },
                    )
                }
            }
            if (page.state != OpenPage.State.Shown) {
                // Whatever the web view shows meanwhile is not the page, and takes no touch.
                Box(Modifier.fillMaxSize().background(Theme.colors.background).pointerInput(Unit) { detectTapGestures {} }) {
                    NoPage(page, session, place, onAsk = {
                        val draft = drafts.of(session.key)
                        val words = resources.getString(R.string.page_start_words, place.address)
                        draft.text = listOf(draft.text.trimEnd(), words).filter(String::isNotEmpty).joinToString("\n\n")
                        ways.write()
                    })
                }
            }
        }
    }
    page.asks?.let { Asked(it, place, page::answer) }
    if (page.signIns.isNotEmpty()) SignIn(place, page::signIn)
}

/** What stands in the page's place while there is none. */
@Composable
private fun NoPage(page: OpenPage, session: SessionOf, place: PagePlace, onAsk: () -> Unit) {
    val context = LocalContext.current
    val machine = session.machine
    val again = @Composable { PillButton(stringResource(R.string.try_again), page::reload) }
    when {
        machine.tooOldForPages -> EmptyState(stringResource(R.string.page_update_machine, machine.name))
        machine.readOnly -> EmptyState(stringResource(R.string.read_only))
        !machine.connected -> Away(machine)
        page.state == OpenPage.State.Outdated -> {
            val (app, name) = remember { page.shower }
            EmptyState(stringResource(R.string.page_update_shower, name)) {
                PillButton(stringResource(R.string.update_now), { context.openStore(app) }, kind = ButtonKind.Primary)
            }
        }
        page.state == OpenPage.State.Silent -> EmptyState(stringResource(R.string.page_silent, place.short)) {
            if (session.known?.chat == true && session.writable) {
                PillButton(stringResource(R.string.page_ask_start), onAsk, kind = ButtonKind.Primary)
            }
            again()
        }
        page.state == OpenPage.State.Missing -> EmptyState(stringResource(R.string.file_gone)) { again() }
        page.state == OpenPage.State.Stopped -> EmptyState(stringResource(R.string.page_stopped)) { again() }
    }
}

private const val BEGUN = 10

/** How much of the page is there: a line that takes no room of its own. */
@Composable
private fun Coming(progress: Int) {
    Box(Modifier.fillMaxWidth().height(Theme.size.chosenLine), contentAlignment = Alignment.BottomStart) {
        Line()
        if (progress < 100) Box(Modifier.fillMaxWidth(progress / 100f).height(Theme.size.chosenLine).background(Theme.colors.secondary))
    }
}

/** Takes what is on show to the agent: its picture, its address and what is selected in it. */
@Composable
private fun TellAction(page: OpenPage, drafts: Drafts, session: SessionOf, place: PagePlace, commands: Commands, onTold: () -> Unit) {
    val window = LocalActivity.current?.window ?: return
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    var takes by remember { mutableStateOf(false) }
    IconAction(
        R.drawable.ic_message_square,
        stringResource(R.string.page_tell),
        onClick = {
            if (takes) return@IconAction
            takes = true
            haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            scope.launch {
                try {
                    val selected = page.selected()
                    val picture = page.picture(window)
                    val draft = drafts.of(session.key)
                    if (picture != null) {
                        val (bytes, ending) = picture
                        val named = place.short.map { if (it.isLetterOrDigit() || it == '.') it else '-' }.joinToString("").take(40).trim('-')
                        val file = drafts.photoFile("$named.$ending")
                        withContext(Dispatchers.IO) { file.writeBytes(bytes) }
                        drafts.attach(draft, session.machine.id, Uri.fromFile(file), commands::report)
                    }
                    draft.text = withPage(draft.text, place.address, selected)
                    onTold()
                } finally {
                    takes = false
                }
            }
        },
        enabled = page.state == OpenPage.State.Shown,
    )
}

@Composable
private fun PageMenu(page: OpenPage, place: PagePlace, ways: PageWays) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    fun then(act: () -> Unit): () -> Unit = {
        open = false
        act()
    }
    Box {
        IconAction(R.drawable.ic_ellipsis, stringResource(R.string.actions_for, page.title ?: place.short), onClick = { open = true })
        Menu(open, onDismiss = { open = false }) {
            MenuItem(stringResource(R.string.back), then { page.goBack() }, enabled = page.canGoBack, icon = R.drawable.ic_arrow_left)
            MenuItem(stringResource(R.string.page_forward), then(page::goForward), enabled = page.canGoForward, icon = R.drawable.ic_arrow_right)
            Line(Modifier.padding(horizontal = Theme.space.x18, vertical = Theme.space.x6))
            MenuItem(
                stringResource(R.string.page_computer),
                then { page.showAsOnComputer(!page.computer) },
                icon = R.drawable.ic_monitor,
                chosen = page.computer,
            )
            MenuItem(stringResource(R.string.page_copy), then { context.copy("Miniphant", place.address) }, icon = R.drawable.ic_copy)
            if (place is PagePlace.InFile) MenuItem(stringResource(R.string.svg_source), then { ways.source(place.path) }, icon = R.drawable.ic_code_xml)
        }
    }
}

/** What a script of the page asks, by the page's name. */
@Composable
private fun Asked(asks: PageAsks, place: PagePlace, onAnswer: (Boolean, String) -> Unit) {
    var text by remember(asks) { mutableStateOf(asks.given.orEmpty()) }
    Sheet(
        title = stringResource(R.string.page_says, place.short.substringBefore('/').ifEmpty { place.short }),
        onDismiss = { onAnswer(false, "") },
        text = asks.says,
        buttons = {
            if (asks.choice) PillButton(stringResource(R.string.cancel), { onAnswer(false, "") }, Modifier.weight(1f))
            PillButton(stringResource(R.string.page_yes), { onAnswer(true, text) }, Modifier.weight(1f), kind = ButtonKind.Primary)
        },
        content = if (asks.given == null) null else ({ PlainField(text, { text = it }, stringResource(R.string.own_answer_hint)) }),
    )
}

/** A page's server asks who the user is. */
@Composable
private fun SignIn(place: PagePlace, onAnswer: (name: String?, password: String) -> Unit) {
    var name by remember { mutableStateOf("") }
    val password = remember { TextFieldState() }
    Sheet(
        title = stringResource(R.string.page_sign_in, place.short.substringBefore('/')),
        onDismiss = { onAnswer(null, "") },
        buttons = {
            PillButton(stringResource(R.string.cancel), { onAnswer(null, "") }, Modifier.weight(1f))
            PillButton(stringResource(R.string.ssh_sign_in), { onAnswer(name, password.text.toString()) }, Modifier.weight(1f), kind = ButtonKind.Primary)
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
            Field(name, { name = it }, stringResource(R.string.ssh_user))
            SecretField(password, stringResource(R.string.ssh_password))
        }
    }
}

/** Opens the system's picker when the page asks for a file. It is always there, as the answer may come to another activity than asked. */
@Composable
fun PagePicker(page: OpenPage) {
    val context = LocalContext.current
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { page.picked(it?.let(::listOf)) }
    val several = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { page.picked(it.ifEmpty { null }) }
    val wants = page.wants
    LaunchedEffect(wants) {
        if (wants == null) return@LaunchedEffect
        page.asked()
        context.stepOut()
        (if (wants.several) several else one).launch(wants.types)
    }
}

// ---------------------------------------------------------------- the ways to it

/** How often a program that says nothing is asked again, each time a little later. */
private const val TRIES = 4
private const val SILENT_MILLIS = 3_000L

/** What the programs of [session] serve, asked for when this comes on show and each time the agent comes to [rest]. */
@Composable
fun rememberServed(hubs: HubRepository, session: SessionOf, shows: Boolean, rest: Boolean): List<Served> {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val served by produceState(emptyList<Served>(), session.key, shows, rest) {
        if (!shows) value = emptyList()
        // A turn that begins has changed nothing yet.
        if (!shows || (!rest && value.isNotEmpty())) return@produceState
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            // One that has said nothing yet may still be building its page.
            for (tries in 0 until TRIES) {
                delay(tries * SILENT_MILLIS)
                val now = try {
                    hubs.pages(session.key.machineId, session.key.sessionId)
                } catch (_: HubException) {
                    // What there was may be there still.
                    return@repeatOnLifecycle
                }
                value = now.filterNot { it.silent }
                if (now.none { it.silent }) return@repeatOnLifecycle
            }
        }
    }
    return served
}

/** Quiet marks over the text field: the page that was left to write about it, and what else is served for the session. */
@Composable
fun PageChips(page: OpenPage, session: SessionOf, served: List<Served>, onAgain: (() -> Unit)?, onOpen: (PagePlace) -> Unit) {
    val open = page.place?.takeIf { page.session == session.key }
    val port = (open as? PagePlace.Served)?.let { ownPort(it.url) }
    val others = served.filter { it.port.toInt() != port }
    if (others.isEmpty() && (open == null || onAgain == null)) return
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
    ) {
        if (open != null && onAgain != null) PageChip(page.title ?: open.short, onAgain)
        for (one in others) {
            val place = PagePlace.Served(pageAddress(one))
            PageChip(one.title ?: place.short) { onOpen(place) }
        }
    }
}

@Composable
private fun PageChip(name: String, onClick: () -> Unit) {
    val spoken = stringResource(R.string.open_named, name)
    // What takes the finger is taller than what shows.
    Box(
        Modifier.heightIn(min = Theme.size.menuItem).clickable(interactionSource = null, indication = null, role = Role.Button, onClick = onClick).semantics(mergeDescendants = true) { contentDescription = spoken },
        contentAlignment = Alignment.Center,
    ) {
        Row(
            Modifier.heightIn(min = Theme.size.chip).clip(Round).background(Theme.colors.fill).padding(horizontal = Theme.space.x12, vertical = Theme.space.x4),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(R.drawable.ic_globe), null, Modifier.size(Theme.space.x14), tint = Theme.colors.secondary)
            Text(name, Modifier.widthIn(max = Theme.size.menu), style = Theme.type.second, color = Theme.colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** What the list of pages has: what is served for the session, what else is, and the session's HTML files; [whole] once all of it was asked for. */
private class Offered(val here: List<Served>, val others: List<Served> = emptyList(), val files: List<String> = emptyList(), val whole: Boolean = false)

/**
 * The pages there are, to choose from or to type one: a port, an address or
 * the path of a file. The session's own come first, and of its files those
 * that are changed.
 */
@Composable
fun PagesSheet(hubs: HubRepository, session: SessionOf, onOpen: (PagePlace) -> Unit, onDismiss: () -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    val key = session.key
    val offered by produceState<Offered?>(null, key) {
        try {
            val here = hubs.pages(key.machineId, key.sessionId)
            value = Offered(here)
            val own = here.map { it.port }
            val others = hubs.pages(key.machineId, null).filter { it.port !in own }
            value = Offered(here, others)
            val changed = if (session.known?.repo == null) emptySet() else hubs.changes(key, null).files.mapTo(HashSet()) { it.path }
            val files = hubs.findFiles(key, ".htm").files.filter(::isPage)
            value = Offered(here, others, files.sortedBy { it !in changed }, whole = true)
        } catch (e: HubException) {
            problem = e.message
        }
    }
    val asked = query.trim()
    fun has(vararg words: String?) = words.any { it?.contains(asked, ignoreCase = true) == true }
    fun fits(page: Served) = has(page.title, page.program, pageAddress(page))
    fun choose(place: PagePlace) {
        // The screen under it may leave with this and come back.
        query = ""
        onDismiss()
        onOpen(place)
    }
    LowerSheet(onDismiss) {
        SheetTitle(stringResource(R.string.pages)) {
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary)
        }
        SearchField(query, { query = it }, stringResource(R.string.pages_search), Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x8))
        val typed = remember(asked) { pageLink(asked, session.known?.cwd)?.place }
        val here = offered?.here.orEmpty().filter { fits(it) }
        val others = offered?.others.orEmpty().filter { fits(it) }
        val files = offered?.files.orEmpty().filter { has(it) }
        val names = session.machine.sessions.associate { it.id to it.name }
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false).navigationBarsPadding()) {
            if (typed != null) {
                item(key = "typed") { PageRow(stringResource(R.string.open_named, typed.short), null, R.drawable.ic_arrow_right) { choose(typed) } }
            }
            served(here, about = { it.program }, ::choose)
            if (others.isNotEmpty()) {
                item(key = "others") { SectionHeader(stringResource(R.string.pages_others), Modifier.padding(top = Theme.space.x12)) }
                served(others, about = { names[it.session] ?: it.program }, ::choose)
            }
            if (files.isNotEmpty()) {
                item(key = "files") { SectionHeader(stringResource(R.string.files), Modifier.padding(top = Theme.space.x12)) }
                items(files, key = { "file/$it" }) { path ->
                    PageRow(path.substringAfterLast('/'), path.substringBeforeLast('/', "").ifEmpty { null }, iconOfFile(path)) { choose(PagePlace.InFile(path)) }
                }
            }
            if (typed == null && here.isEmpty() && others.isEmpty() && files.isEmpty()) {
                item(key = "none") {
                    when {
                        problem != null -> Problem(problem.orEmpty())
                        offered?.whole != true -> Loading(stringResource(R.string.new_session_reading))
                        else -> Note(stringResource(if (asked.isEmpty()) R.string.pages_none else R.string.search_none))
                    }
                }
            }
        }
    }
}

private fun LazyListScope.served(pages: List<Served>, about: (Served) -> String, onOpen: (PagePlace) -> Unit) {
    items(pages, key = { "port/${it.port}" }) { page ->
        val place = PagePlace.Served(pageAddress(page))
        PageRow(page.title ?: place.short, listOfNotNull(place.short.takeIf { page.title != null }, about(page)).joinToString(" · "), R.drawable.ic_globe) { onOpen(place) }
    }
}

@Composable
private fun PageRow(title: String, second: String?, icon: Int, onClick: () -> Unit) {
    ListRow(title, second, onClick) { Icon(painterResource(icon), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.secondary) }
}
