package dev.miniphant.app.ui

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.net.toUri
import dev.miniphant.app.R
import dev.miniphant.app.Update
import dev.miniphant.app.Updates
import dev.miniphant.app.stepOut

/** That the machines have a newer Miniphant than this phone, and the way to it. */
@Composable
fun UpdateCard(updates: Updates, update: Update, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    // Android asks once whether Miniphant may install apps, on a page of its own.
    val allow = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (updates.allowed) updates.install()
    }
    fun install() {
        updates.install()
        if (updates.allowed) return
        context.stepOut()
        allow.launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${context.packageName}".toUri()))
    }
    CardOf(modifier) {
        Row(
            Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.update_there, update.release.toString()), style = Theme.type.body)
                Text(
                    when (update) {
                        is Update.There -> stringResource(R.string.update_why)
                        is Update.Loading -> stringResource(R.string.update_loading, update.percent)
                        is Update.Installing -> stringResource(R.string.update_installing)
                        is Update.Failed -> stringResource(update.why)
                    },
                    style = Theme.type.second,
                    color = if (update is Update.Failed) Theme.colors.danger else Theme.colors.secondary,
                )
            }
            when (update) {
                is Update.There -> PillButton(stringResource(R.string.update_now), ::install, kind = ButtonKind.Primary, small = true)
                is Update.Failed -> PillButton(stringResource(R.string.try_again), ::install, small = true)
                is Update.Loading, is Update.Installing -> Unit
            }
        }
    }
}
