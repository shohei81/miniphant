package dev.miniphant.app.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Appearance
import dev.miniphant.app.Habits
import dev.miniphant.app.NotificationKind
import dev.miniphant.app.Notifier
import dev.miniphant.app.R
import dev.miniphant.app.SshKeys
import dev.miniphant.app.UserDevices
import kotlin.math.roundToInt

/** The pages behind Settings; [key] is how the back stack writes them down. */
enum class SettingsPage(val key: String) {
    Look("look"),
    Colours("colours"),
    Agents("agents"),
    Folder("folder"),
    QuickPrompts("quick-prompts"),
    Conversation("conversation"),
    Terminal("terminal"),
    Keys("keys"),
    Notifications("notifications"),
    Devices("devices"),
    Security("security"),
    SshKeys("ssh-keys"),
    ImportKey("import-key"),
    About("about"),
    Licences("licences"),
    Log("log"),
}

/** The settings by what they are about, each with what is chosen there. */
@Composable
fun SettingsScreen(appearance: Appearance, habits: Habits, notifier: Notifier, keys: SshKeys, yours: UserDevices, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    Page(top = { DetailBar(stringResource(R.string.settings), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(label = null) {
                row { SettingsRow(stringResource(R.string.settings_look), icon = R.drawable.ic_palette, second = lookNow(appearance), onClick = { onPage(SettingsPage.Look) }) }
                row { SettingsRow(stringResource(R.string.settings_agents), icon = R.drawable.ic_bot, second = agentsNow(habits), onClick = { onPage(SettingsPage.Agents) }) }
                row {
                    SettingsRow(
                        stringResource(R.string.settings_conversation),
                        icon = R.drawable.ic_message_square,
                        second = conversationNow(habits),
                        onClick = { onPage(SettingsPage.Conversation) },
                    )
                }
                row { SettingsRow(stringResource(R.string.settings_terminal), icon = R.drawable.ic_square_terminal, second = terminalNow(habits), onClick = { onPage(SettingsPage.Terminal) }) }
            }
            SettingsGroup(label = null) {
                row {
                    SettingsRow(
                        stringResource(R.string.settings_notifications),
                        icon = R.drawable.ic_bell,
                        second = notificationsNow(habits, notifier),
                        onClick = { onPage(SettingsPage.Notifications) },
                    )
                }
                row {
                    SettingsRow(
                        stringResource(R.string.your_devices),
                        icon = R.drawable.ic_monitor_smartphone,
                        second = devicesNow(yours),
                        onClick = { onPage(SettingsPage.Devices) },
                    )
                }
                row { SettingsRow(stringResource(R.string.settings_security), icon = R.drawable.ic_lock, second = securityNow(habits, keys), onClick = { onPage(SettingsPage.Security) }) }
            }
            SettingsGroup(label = null) {
                row { SettingsRow(stringResource(R.string.settings_about), icon = R.drawable.ic_info, value = rememberVersion(), onClick = { onPage(SettingsPage.About) }) }
            }
        }
    }
}

@Composable
fun rememberVersion(): String {
    val context = LocalContext.current
    return remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
}

/** Several facts in one line, joined as the language does it. */
@Composable
private fun joined(vararg facts: String): String = facts.joinToString(stringResource(R.string.list_comma))

@Composable
private fun lookNow(appearance: Appearance): String {
    val theme by appearance.theme.flow.collectAsStateWithLifecycle()
    val light by appearance.light.flow.collectAsStateWithLifecycle()
    val dark by appearance.dark.flow.collectAsStateWithLifecycle()
    val family by appearance.colors.flow.collectAsStateWithLifecycle()
    family?.let { return joined(stringResource(theme.label), it) }
    return stringResource(R.string.look_sum, stringResource(theme.label), stringResource(light.label), stringResource(dark.label))
}

@Composable
private fun agentsNow(habits: Habits): String {
    val folder by habits.folder.flow.collectAsStateWithLifecycle()
    return folder?.let { stringResource(R.string.agents_sum, it) } ?: stringResource(R.string.agents_sum_last)
}

@Composable
private fun conversationNow(habits: Habits): String {
    val open by habits.stepsOpen.flow.collectAsStateWithLifecycle()
    return stringResource(if (open) R.string.steps_open_sum else R.string.steps_folded_sum)
}

@Composable
private fun terminalNow(habits: Habits): String {
    val points by habits.terminalText.flow.collectAsStateWithLifecycle()
    val keys by habits.rowKeys.flow.collectAsStateWithLifecycle()
    return stringResource(R.string.terminal_sum, points.roundToInt(), keys.sumOf { it.caps.size })
}

@Composable
private fun notificationsNow(habits: Habits, notifier: Notifier): String {
    if (NotificationKind.Waiting !in rememberAllowed(notifier)) return stringResource(R.string.waiting_off)
    val waiting by habits.tellsWaiting.flow.collectAsStateWithLifecycle()
    val finished by habits.tellsFinished.flow.collectAsStateWithLifecycle()
    val notices by habits.tellsNotices.flow.collectAsStateWithLifecycle()
    return stringResource(
        when {
            waiting && finished -> R.string.notifications_both
            waiting -> R.string.notifications_waiting
            finished -> R.string.notifications_finished
            notices -> R.string.notifications_notices
            else -> R.string.notifications_kind_off
        },
    )
}

@Composable
private fun devicesNow(yours: UserDevices): String {
    val others = yours.state.collectAsStateWithLifecycle().value.others
    if (others.isEmpty()) return stringResource(R.string.only_this_phone)
    return joined(*others.map { it.name }.toTypedArray())
}

@Composable
private fun securityNow(habits: Habits, keys: SshKeys): String {
    val locks by habits.locks.flow.collectAsStateWithLifecycle()
    val count = keys.keys.collectAsStateWithLifecycle().value.size
    val lock = stringResource(if (locks) R.string.lock_on else R.string.lock_off)
    return if (count == 0) lock else joined(lock, pluralStringResource(R.plurals.keys_count, count, count))
}
