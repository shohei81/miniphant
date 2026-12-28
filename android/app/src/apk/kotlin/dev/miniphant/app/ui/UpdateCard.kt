package dev.miniphant.app.ui

import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.Habits
import dev.miniphant.app.R
import dev.miniphant.app.Stop
import dev.miniphant.app.Update
import dev.miniphant.app.Updates
import dev.miniphant.app.stepOut
import kotlinx.coroutines.delay

/** How long the app stays in front at most while Android puts the new one in its place, unless something waits for the user. */
private const val INSTALLS_MILLIS = 30_000L

/** The card for the release that the machines have and this phone does not; null while there is none. */
@Composable
fun rememberUpdateCard(updates: Updates): (@Composable (Modifier) -> Unit)? {
    val update by updates.state.collectAsStateWithLifecycle()
    return update?.let { known -> { modifier -> UpdateCard(updates, known, modifier) } }
}

/** Whether updates come by themselves. Android before 12 asks about every one, so there none can. */
@Composable
fun UpdateChoices(updates: Updates, habits: Habits) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    val alone by habits.updatesAlone.flow.collectAsStateWithLifecycle()
    val first = stringResource(R.string.update_alone_first).takeUnless { updates.allowed }
    SettingsGroup(label = null, footer = listOfNotNull(stringResource(R.string.update_alone_hint), first).joinToString("\n")) {
        row { SwitchRow(stringResource(R.string.update_alone), alone, { habits.updatesAlone.value = it }, icon = R.drawable.ic_download) }
    }
}

/** That the machines have a newer Miniphant than this phone, and the way to it, also from where it stopped. */
@Composable
private fun UpdateCard(updates: Updates, update: Update, modifier: Modifier) {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    // Android asks once whether Miniphant may install apps, on a page of its own.
    val allow = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {}
    val installing = update is Update.Installing
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle, installing) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            updates.back()
            if (!installing) return@repeatOnLifecycle
            delay(INSTALLS_MILLIS)
            updates.unanswered()
        }
    }
    fun install() {
        updates.install()
        if (updates.allowed) return
        context.stepOut()
        allow.launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${context.packageName}".toUri()))
    }
    val here = stringResource(R.string.update_here, updates.here)
    CardOf(modifier) {
        Column(
            Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x12), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }) {
                    Text(stringResource(R.string.update_to, update.release.toString()), style = Theme.type.body)
                    Text(
                        when (update) {
                            is Update.There -> here
                            is Update.Loading -> stringResource(R.string.update_loading, update.percent)
                            is Update.Installing -> stringResource(R.string.update_installing)
                            is Update.Stopped -> stringResource(R.string.update_still, updates.here)
                        },
                        style = Theme.type.second,
                        color = if (update is Update.Stopped) Theme.colors.danger else Theme.colors.secondary,
                    )
                }
                if (update is Update.There) PillButton(stringResource(R.string.update_now), ::install, kind = ButtonKind.Primary, small = true)
            }
            if (update !is Update.Stopped) return@Column
            Text(stringResource(update.at.how), style = Theme.type.second)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                val way = if (update.at == Stop.Permission) R.string.open_settings else R.string.try_again
                PillButton(stringResource(way), ::install, kind = ButtonKind.Primary, small = true)
                if (update.at == Stop.TurnedDown) {
                    PillButton(stringResource(R.string.update_browser), { links.openUri(update.release.file) }, small = true)
                }
            }
        }
    }
}
