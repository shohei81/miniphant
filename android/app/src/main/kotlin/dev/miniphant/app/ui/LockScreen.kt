package dev.miniphant.app.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.miniphant.app.Lock
import dev.miniphant.app.R

/**
 * Over everything while the app is locked. It is a window of its own, above
 * the sheets and dialogs that were open when the app was left.
 */
@Composable
fun LockScreen(lock: Lock) {
    val activity = LocalActivity.current ?: return
    val title = stringResource(R.string.unlock)
    fun ask() = lock.ask(activity, title, lock::opened)
    val density = LocalDensity.current
    Dialog(
        onDismissRequest = { activity.moveTaskToBack(true) },
        properties = DialogProperties(dismissOnClickOutside = false, usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val view = LocalView.current
        val dark = Theme.colors.dark
        SideEffect {
            val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).isAppearanceLightStatusBars = !dark
        }
        LifecycleResumeEffect(Unit) {
            if (lock.locked.value) ask()
            onPauseOrDispose {}
        }
        CompositionLocalProvider(LocalDensity provides density) {
            Column(
                Modifier.fillMaxSize().background(Theme.colors.background).padding(Theme.space.x32),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x16, Alignment.CenterVertically),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(painterResource(R.drawable.ic_miniphant), null, Modifier.size(Theme.size.brand), tint = Theme.colors.ink)
                Text(stringResource(R.string.locked), style = Theme.type.pageTitle)
                PillButton(title, ::ask, kind = ButtonKind.Primary, icon = R.drawable.ic_fingerprint)
            }
        }
    }
}
