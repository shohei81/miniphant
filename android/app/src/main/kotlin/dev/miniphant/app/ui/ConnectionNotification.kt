package dev.miniphant.app.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Habits
import dev.miniphant.app.NotificationKind
import dev.miniphant.app.Notifier
import dev.miniphant.app.R

/** The kinds of notification Android shows now, read again whenever the user may have changed that in its settings. */
@Composable
fun rememberAllowed(notifier: Notifier): Set<NotificationKind> {
    val switched by notifier.switched.collectAsStateWithLifecycle()
    fun read() = NotificationKind.entries.filter(notifier::allowed).toSet()
    var allowed by remember(switched) { mutableStateOf(read()) }
    LifecycleResumeEffect(switched) {
        allowed = read()
        onPauseOrDispose {}
    }
    return allowed
}

/** Offers, once, to hide the notification of the connection for good, to whoever swiped it away; null for everybody else. */
@Composable
fun rememberHidingOffer(notifier: Notifier, habits: Habits): (@Composable (Modifier) -> Unit)? {
    val context = LocalContext.current
    val activity = LocalActivity.current
    val shown = NotificationKind.Connection in rememberAllowed(notifier)
    var offers by rememberSaveable { mutableStateOf(false) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) {
        if (habits.connectionSwiped.value && !habits.hidingOffered.value) {
            habits.hidingOffered.value = true
            offers = true
        }
    }
    // Folding the phone makes the page anew, which is no leaving.
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { if (activity?.isChangingConfigurations != true) offers = false }
    if (!offers || !shown) return null
    return { modifier ->
        CardOf(modifier) {
            Row(
                Modifier.padding(start = Theme.space.x16),
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(stringResource(R.string.connection_hide_offer), Modifier.weight(1f).padding(vertical = Theme.space.x12), style = Theme.type.second)
                PillButton(
                    stringResource(R.string.connection_hide),
                    { context.startActivity(notifier.settings(NotificationKind.Connection)) },
                    small = true,
                )
                IconAction(R.drawable.ic_x, stringResource(R.string.close), { offers = false }, tint = Theme.colors.secondary)
            }
        }
    }
}
