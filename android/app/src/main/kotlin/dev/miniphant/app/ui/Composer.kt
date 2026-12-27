package dev.miniphant.app.ui

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.compose.ui.unit.DpOffset
import dev.miniphant.app.Attachment
import dev.miniphant.app.Draft
import dev.miniphant.app.Drafts
import dev.miniphant.app.R
import dev.miniphant.app.agentName
import dev.miniphant.app.isNearlyFull
import dev.miniphant.app.openAppSettings
import dev.miniphant.app.stepOut
import uniffi.mphant_ffi.ContextUse
import uniffi.mphant_ffi.contextPercent

/** The most photos chosen at once. */
private const val PHOTOS = 10

/** Opens the camera, the photos or the files of this phone, for something to attach. */
class Picker(val camera: () -> Unit, val photos: () -> Unit, val files: () -> Unit)

/** A [Picker] whose finds go to [onPicked]. The way to allow the camera is shown where [commands] report. */
@Composable
fun rememberPicker(drafts: Drafts, commands: Commands, onPicked: (List<Uri>) -> Unit): Picker {
    val context = LocalContext.current
    val picked by rememberUpdatedState(onPicked)
    val allows = stringResource(R.string.camera_denied)
    val settings = stringResource(R.string.open_settings) to context::openAppSettings
    // The camera app may outlive this activity, so where it writes is kept.
    var photo by rememberSaveable { mutableStateOf<Uri?>(null) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        val uri = photo
        if (taken && uri != null) picked(listOf(uri))
        photo = null
    }
    val shoot = {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.photos", drafts.photoFile())
        photo = uri
        try {
            context.stepOut()
            camera.launch(uri)
        } catch (_: ActivityNotFoundException) {
            commands.report(allows, settings)
        }
    }
    // An app that may use the camera itself has to be allowed to before it can ask the camera app.
    val allow = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) shoot() else commands.report(allows, settings)
    }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(PHOTOS)) { picked(it) }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked(it) }
    return Picker(
        camera = {
            val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
            if (granted == PackageManager.PERMISSION_GRANTED) shoot() else allow.launch(Manifest.permission.CAMERA)
        },
        photos = {
            context.stepOut()
            photos.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
        },
        files = {
            context.stepOut()
            files.launch(arrayOf("*/*"))
        },
    )
}

/** The ways to attach something, as items of a menu; [enabled] while the machine can take it. */
@Composable
fun AttachItems(picker: Picker, enabled: Boolean = true, close: () -> Unit) {
    val context = LocalContext.current
    if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
        MenuItem(
            stringResource(R.string.attach_camera),
            onClick = {
                close()
                picker.camera()
            },
            enabled = enabled,
            icon = R.drawable.ic_camera,
        )
    }
    MenuItem(
        stringResource(R.string.attach_photos),
        onClick = {
            close()
            picker.photos()
        },
        enabled = enabled,
        icon = R.drawable.ic_image,
    )
    MenuItem(
        stringResource(R.string.attach_files),
        onClick = {
            close()
            picker.files()
        },
        enabled = enabled,
        icon = R.drawable.ic_paperclip,
    )
}

/**
 * Where something is said to an agent: a panel with what is attached, the
 * field, and a row under it: `+` with [menu], a chip with the agent's mark and
 * what it says of itself ([about]), which leads to its modes and model
 * ([onAgent]), and the round button. It sends; while a turn runs and there is
 * nothing to send, [onStop] is given and it stops the turn instead, in the
 * same place and size. What is written while the machine is not [there]
 * waits for it; the agent's own dialogs do not. How full the agent's
 * [context] is stands beside the chip, and once it is nearly full over the
 * field; [onShorten] is given the command that shortens it.
 */
@Composable
fun Composer(
    draft: Draft,
    agent: String?,
    placeholder: String,
    returnSends: Boolean,
    onSend: () -> Unit,
    onRemove: (Attachment) -> Unit,
    onRetry: (Attachment) -> Unit,
    onAgent: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    there: Boolean = true,
    onStop: (() -> Unit)? = null,
    about: String = "",
    context: ContextUse? = null,
    onShorten: (String) -> Unit = {},
    focus: FocusRequester = remember { FocusRequester() },
    menu: @Composable ColumnScope.(close: () -> Unit) -> Unit,
) {
    val colors = Theme.colors
    val haptics = LocalHapticFeedback.current
    val state = rememberText(draft.text) { draft.text = it }
    val stops = onStop != null && draft.empty
    val ready = enabled && (stops || (!draft.empty && draft.complete))
    val send by rememberUpdatedState {
        if (ready && !stops) {
            haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            onSend()
        }
    }
    var open by remember { mutableStateOf(false) }
    val percent = context?.let(::contextPercent)?.toInt()
    val nearlyFull = isNearlyFull(percent)
    Box(modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8)) {
        Panel(Modifier.alpha(if (enabled) 1f else Theme.DIMMED)) {
            if (context != null && percent != null && nearlyFull) {
                NearlyFull(percent, context.compact, onShorten.takeIf { enabled })
            }
            if (draft.attachments.isNotEmpty()) {
                AttachedTiles(
                    draft.attachments,
                    onRemove,
                    onRetry,
                    Modifier.fillMaxWidth().padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x14),
                )
            }
            BasicTextField(
                state = state,
                modifier = Modifier
                    // Where there is little room, the row under it comes first.
                    .weight(1f, fill = false)
                    .fillMaxWidth()
                    .focusRequester(focus)
                    .padding(start = Theme.space.x16, end = Theme.space.x16, top = if (draft.attachments.isEmpty() && !nearlyFull) Theme.space.x14 else Theme.space.x8, bottom = Theme.space.x8)
                    .semantics { contentDescription = placeholder },
                enabled = enabled,
                textStyle = Theme.type.body.copy(color = colors.ink),
                keyboardOptions = if (returnSends) KeyboardOptions(imeAction = ImeAction.Send) else KeyboardOptions.Default,
                onKeyboardAction = { default -> if (returnSends) send() else default() },
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 8),
                cursorBrush = SolidColor(colors.accent),
                decorator = TextFieldDecorator { inner ->
                    Box {
                        if (state.text.isEmpty()) {
                            Text(
                                placeholder,
                                style = Theme.type.body,
                                color = colors.tertiary,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        inner()
                    }
                },
            )
            Row(
                Modifier.fillMaxWidth().padding(start = Theme.space.x4, end = Theme.space.x6, bottom = Theme.space.x6),
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x2),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconAction(R.drawable.ic_plus, stringResource(R.string.composer_more), onClick = { open = true }, enabled = enabled)
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                    val name = agent?.let(::agentName).orEmpty()
                    Row(
                        Modifier
                            .weight(1f, fill = false)
                            .heightIn(min = Theme.size.chip)
                            .clip(Round)
                            .background(colors.fill)
                            .clickable(enabled = enabled && there, role = Role.Button, onClickLabel = stringResource(R.string.agent_open), onClick = onAgent)
                            .padding(start = Theme.space.x10, end = Theme.space.x12, top = Theme.space.x4, bottom = Theme.space.x4),
                        horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        AgentMark(agent, size = Theme.space.x14)
                        Text(about.ifEmpty { name }, style = Theme.type.second, color = colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    if (context != null) ContextFigure(context, percent, onShorten.takeIf { enabled })
                }
                Box(
                    Modifier
                        .size(Theme.size.iconButton)
                        .clip(CircleShape)
                        .clickable(
                            interactionSource = null,
                            indication = ripple(color = colors.onAccent),
                            enabled = ready,
                            role = Role.Button,
                            onClick = {
                                if (stops) {
                                    haptics.performHapticFeedback(HapticFeedbackType.Reject)
                                    onStop()
                                } else {
                                    send()
                                }
                            },
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        Modifier.size(Theme.size.send).background(if (ready) colors.accent else colors.fill, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (stops) {
                            val stop = stringResource(R.string.stop)
                            Box(
                                Modifier
                                    .size(Theme.space.x12)
                                    .background(if (ready) colors.onAccent else colors.tertiary, RoundedCornerShape(Theme.radius.small))
                                    .semantics { contentDescription = stop },
                            )
                        } else {
                            Icon(
                                painterResource(R.drawable.ic_arrow_up),
                                stringResource(R.string.send),
                                Modifier.size(Theme.size.rowIcon),
                                tint = if (ready) colors.onAccent else colors.tertiary,
                            )
                        }
                    }
                }
            }
        }
        // Over the whole of it, so that what is written stays in view.
        Menu(open, onDismiss = { open = false }, offset = DpOffset(Theme.size.none, -Theme.space.x8)) { menu { open = false } }
    }
}
