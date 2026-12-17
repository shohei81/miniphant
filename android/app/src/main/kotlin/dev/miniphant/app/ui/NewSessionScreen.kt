package dev.miniphant.app.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SESSION_HARNESSES
import dev.miniphant.app.SessionKey
import dev.miniphant.app.rememberingFolder
import dev.miniphant.app.sessionFolders

/**
 * Opens a session in herdr on [machine]: the folder it works in (recent ones
 * first, or a path typed), then what runs in it, which opens it. [onOpened]
 * hears the session, or null for a plain shell, which is no agent and so not
 * in the session list.
 */
@Composable
fun NewSessionScreen(
    hubs: HubRepository,
    machine: MachineState?,
    onOpened: (SessionKey?) -> Unit,
    onBack: () -> Unit,
) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val prefs = LocalContext.current.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val key = "folders.${machine.id}"
    val recent = remember(key) { prefs.getString(key, null)?.split('\n')?.filter { it.isNotEmpty() }.orEmpty() }
    val offered = sessionFolders(recent, machine.sessions.map { it.cwd })
    var folder by rememberSaveable { mutableStateOf(offered.firstOrNull().orEmpty()) }
    val chosen = folder.trim()

    fun open(harness: String?) = commands.send {
        val session = hubs.openSession(machine.id, chosen, harness)
        prefs.edit { putString(key, rememberingFolder(chosen, recent).joinToString("\n")) }
        onOpened(session.takeIf { harness != null })
    }

    Page(
        top = { DetailBar(stringResource(R.string.new_session), onBack, second = machine.name) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            Field(
                value = folder,
                onValueChange = { folder = it },
                label = stringResource(R.string.new_session_folder, machine.name),
                placeholder = "/path/to/repository",
            )
            for (path in offered) {
                ListRow(
                    path.substringAfterLast('/').ifEmpty { path },
                    path,
                    onClick = { folder = path },
                )
            }
            FormText(stringResource(R.string.new_session_runs))
            for (harness in SESSION_HARNESSES) {
                ListRow(
                    harness ?: stringResource(R.string.new_session_shell),
                    stringResource(R.string.new_session_in, chosen.substringAfterLast('/').ifEmpty { chosen }),
                    onClick = { if (chosen.isNotEmpty() && !commands.busy) open(harness) },
                )
            }
            if (commands.busy) Loading(stringResource(R.string.new_session_opening), rail = Theme.space.x4)
        }
    }
}

/** Where the folders sessions were opened in are kept, per machine. */
private const val PREFS = "new_session"
