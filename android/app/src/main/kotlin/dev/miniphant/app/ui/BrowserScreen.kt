package dev.miniphant.app.ui

import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.BrowserFrame
import uniffi.mphant_ffi.BrowserInput
import uniffi.mphant_ffi.BrowserListener
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.PointerAction
import uniffi.mphant_ffi.PointerButton
import uniffi.mphant_ffi.Status

/** One picture of a bot's browser; [picture] is null for one that could not be read, which keeps the one before. */
private class Shown(val frame: BrowserFrame, val picture: ImageBitmap?)

/** Hears a browser's pictures on the client core's threads, and reads each into something to draw. */
private class Pictures : BrowserListener {
    val shown = MutableStateFlow<Shown?>(null)

    override fun frame(frame: BrowserFrame, jpeg: ByteArray) {
        val bitmap = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size)
        shown.value = Shown(frame, bitmap?.asImageBitmap() ?: shown.value?.picture)
    }

    override fun closed() {
        shown.value = null
    }
}

/**
 * A bot's browser as the hub shows it: its page, live. A phone that may
 * control the machine takes it over to click, scroll, type and open an
 * address in it, to sign in for the bot or do what the bot may not, and
 * hands it back; a read-only phone watches. With [takeOver] the screen
 * takes it over as it opens.
 */
@Composable
fun BrowserScreen(
    hubs: HubRepository,
    machine: MachineState?,
    name: String,
    takeOver: Boolean,
    onBack: () -> Unit,
) {
    val bot = machine?.bots?.find { it.name == name }
    if (machine == null || (bot == null && machine.bots != null)) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val key = BotKey(machine.id, name)
    val title = bot?.title ?: name
    val connected = machine.status is Status.Connected
    val held = key in hubs.takenOver.collectAsStateWithLifecycle().value
    val open = bot?.browser == true
    val scope = rememberCoroutineScope()
    // What the hub refused, e.g. "the hub is too old", said under the page.
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun act(command: suspend () -> Unit) {
        scope.launch {
            busy = true
            problem = null
            try {
                command()
            } catch (e: HubException) {
                problem = e.message
            } finally {
                busy = false
            }
        }
    }

    val pictures = remember(key) { Pictures() }
    val shown by pictures.shown.collectAsStateWithLifecycle()
    // Pictures come while the browser is open, which taking it over makes it.
    LaunchedEffect(key, connected, open || held) {
        if (connected && (open || held)) {
            try {
                hubs.watchBrowser(key, pictures)
            } catch (e: HubException) {
                problem = e.message
            }
        }
    }
    DisposableEffect(key) { onDispose { hubs.leaveBrowser(key, pictures) } }
    // The next picture is asked for once this one has been drawn, so a slow
    // phone gets fewer of them rather than a queue.
    val seq = shown?.frame?.seq
    LaunchedEffect(seq) {
        if (seq == null) return@LaunchedEffect
        withFrameNanos {}
        try {
            hubs.frameSeen(key, seq)
        } catch (_: HubException) {
            // Gone with the connection; watching starts again with it.
        }
    }

    var started by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(connected) {
        if (takeOver && !started && connected && machine.controllable) {
            started = true
            act { hubs.takeOver(key) }
        }
    }

    val inputs = remember(key) { Channel<BrowserInput>(Channel.UNLIMITED) }
    LaunchedEffect(key) {
        var next: BrowserInput? = null
        while (true) {
            var input = next ?: inputs.receive()
            next = null
            // Scrolls that piled up while one was on its way go as one.
            while (input is BrowserInput.Wheel) {
                val after = inputs.tryReceive().getOrNull() ?: break
                if (after !is BrowserInput.Wheel) {
                    next = after
                    break
                }
                input = BrowserInput.Wheel(input.x, input.y, input.dx + after.dx, input.dy + after.dy)
            }
            try {
                hubs.browserInput(key, input)
            } catch (e: HubException) {
                problem = e.message
            }
        }
    }

    fun leave() {
        if (held) hubs.handBack(key)
        onBack()
    }
    BackHandler(onBack = ::leave)

    Page(
        top = { DetailBar(title, ::leave, second = stringResource(R.string.browser)) },
        keyboard = true,
    ) { padding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(vertical = Theme.space.x12),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            val sides = Modifier.padding(horizontal = Theme.space.x12)
            val frame = shown?.frame
            val picture = shown?.picture
            if (frame != null && picture != null) {
                PagePicture(frame, picture, stringResource(R.string.browser_page_picture, title), held, sides) {
                    inputs.trySend(it)
                }
                Column(sides.padding(horizontal = Theme.space.x4)) {
                    // A page without a title of its own is called by its address, said below.
                    if (frame.title.isNotEmpty() && frame.title != frame.url) {
                        Text(frame.title, style = Theme.type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Text(
                        frame.url,
                        style = Theme.type.label,
                        color = Theme.colors.secondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            } else {
                Box(
                    sides
                        .fillMaxWidth()
                        .aspectRatio(EMPTY_PAGE)
                        .border(Theme.size.line, Theme.colors.line, RoundedCornerShape(Theme.radius.control)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (connected && (open || held || busy)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8), verticalAlignment = Alignment.CenterVertically) {
                            Spinner()
                            Text(stringResource(R.string.browser_opening), style = Theme.type.second, color = Theme.colors.secondary)
                        }
                    } else {
                        EmptyState(stringResource(R.string.browser_closed_note))
                    }
                }
            }
            problem?.let { FormText(it, sides.padding(horizontal = Theme.space.x4), problem = true) }
            when {
                machine.readOnly -> FormText(stringResource(R.string.read_only), sides.padding(horizontal = Theme.space.x4))
                held -> TakenOver(
                    url = frame?.url.orEmpty(),
                    onInput = { inputs.trySend(it) },
                    onHandBack = { hubs.handBack(key) },
                    enabled = connected,
                )
                else -> PillButton(
                    stringResource(R.string.browser_take_over),
                    onClick = { act { hubs.takeOver(key) } },
                    sides.fillMaxWidth(),
                    kind = ButtonKind.Primary,
                    enabled = connected && machine.controllable && !busy,
                )
            }
        }
    }
}

/** How tall the place of a page not yet seen is, for its width. */
private const val EMPTY_PAGE = 16f / 10f

/**
 * The page as last seen. Taken over, a tap on it clicks there, a double tap
 * double-clicks, and a drag scrolls, in the picture's own pixels.
 */
@Composable
private fun PagePicture(
    frame: BrowserFrame,
    picture: ImageBitmap,
    description: String,
    held: Boolean,
    modifier: Modifier,
    onInput: (BrowserInput) -> Unit,
) {
    var size by remember { mutableStateOf(IntSize.Zero) }
    val width = frame.width.toInt()
    val height = frame.height.toInt()
    val current by rememberUpdatedState(Triple(size, width, height))
    fun at(offset: Offset): Pair<Int, Int> {
        val (box, w, h) = current
        if (box.width == 0 || box.height == 0) return 0 to 0
        return (offset.x * w / box.width).toInt() to (offset.y * h / box.height).toInt()
    }
    fun click(offset: Offset, clicks: UInt) {
        val (x, y) = at(offset)
        onInput(BrowserInput.Pointer(PointerAction.DOWN, x, y, PointerButton.LEFT, clicks))
        onInput(BrowserInput.Pointer(PointerAction.UP, x, y, PointerButton.LEFT, clicks))
    }
    Image(
        picture,
        description,
        modifier
            .fillMaxWidth()
            .aspectRatio(if (width > 0 && height > 0) width.toFloat() / height else EMPTY_PAGE)
            .clip(RoundedCornerShape(Theme.radius.control))
            .border(Theme.size.line, Theme.colors.line, RoundedCornerShape(Theme.radius.control))
            .onSizeChanged { size = it }
            .then(
                if (!held) {
                    Modifier
                } else {
                    Modifier
                        .pointerInput(Unit) {
                            detectTapGestures(
                                onTap = { click(it, 1u) },
                                onDoubleTap = {
                                    click(it, 1u)
                                    click(it, 2u)
                                },
                            )
                        }
                        .pointerInput(Unit) {
                            detectDragGestures { change, drag ->
                                change.consume()
                                val (x, y) = at(change.position)
                                val (box, w, h) = current
                                if (box.width == 0 || box.height == 0) return@detectDragGestures
                                // The finger moves the page: up scrolls down.
                                val dx = (-drag.x * w / box.width).toInt()
                                val dy = (-drag.y * h / box.height).toInt()
                                if (dx != 0 || dy != 0) onInput(BrowserInput.Wheel(x, y, dx, dy))
                            }
                        }
                },
            ),
        contentScale = ContentScale.FillBounds,
    )
}

/** What the user has while the browser is theirs: an address to open, text and keys to type, and handing it back. */
@Composable
private fun TakenOver(url: String, onInput: (BrowserInput) -> Unit, onHandBack: () -> Unit, enabled: Boolean) {
    var address by rememberSaveable { mutableStateOf("") }
    var text by rememberSaveable { mutableStateOf("") }
    val sides = Modifier.padding(horizontal = Theme.space.x12)
    FormText(stringResource(R.string.browser_taken_over), sides.padding(horizontal = Theme.space.x4))
    Column {
        Composer(
            address,
            { address = it },
            placeholder = url.ifEmpty { stringResource(R.string.browser_address) },
            onSend = {
                val typed = address.trim()
                onInput(BrowserInput.Navigate(if ("://" in typed) typed else "https://$typed"))
                address = ""
            },
            enabled = enabled,
            maxLines = 1,
            compact = true,
        )
        Composer(
            text,
            { text = it },
            placeholder = stringResource(R.string.browser_type),
            onSend = {
                onInput(BrowserInput.Text(text))
                text = ""
            },
            enabled = enabled,
            compact = true,
        )
    }
    Row(sides, horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        for ((label, key) in listOf(
            R.string.browser_key_enter to "Enter",
            R.string.browser_key_backspace to "Backspace",
            R.string.browser_key_tab to "Tab",
        )) {
            PillButton(stringResource(label), onClick = { onInput(BrowserInput.Key(key)) }, enabled = enabled, small = true)
        }
    }
    PillButton(
        stringResource(R.string.browser_hand_back),
        onClick = onHandBack,
        sides.fillMaxWidth(),
        kind = ButtonKind.Primary,
        enabled = enabled,
    )
}
