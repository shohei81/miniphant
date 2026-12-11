package dev.miniphant.app.ui

import android.content.ClipData
import android.content.Intent
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.ArchiveTask
import dev.miniphant.app.Archives
import dev.miniphant.app.BotKey
import dev.miniphant.app.MachineState
import dev.miniphant.app.R

/**
 * What an export or import of a bot shows over whichever screen is open:
 * how far it got, the questions only the user can answer, how it ended. An
 * export that is done goes on to the share sheet.
 */
@Composable
fun ArchiveSheets(archives: Archives, machines: List<MachineState>, onOpenBot: (BotKey) -> Unit) {
    val task by archives.task.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val resources = LocalResources.current
    fun machineName(id: String) = machines.find { it.id == id }?.name.orEmpty()

    when (val current = task) {
        null -> {}

        is ArchiveTask.Moving -> Sheet(
            title = stringResource(if (current.export) R.string.export_moving else R.string.import_moving, current.title),
            // Only Cancel ends it; a stray tap beside the sheet should not.
            onDismiss = {},
            buttons = { PillButton(stringResource(R.string.cancel), archives::cancel, Modifier.weight(1f)) },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                if (current.total > 0) {
                    ProgressBar(current.done.toFloat() / current.total)
                    Text(
                        stringResource(
                            R.string.transfer_progress,
                            Formatter.formatShortFileSize(context, current.done),
                            Formatter.formatShortFileSize(context, current.total),
                        ),
                        style = Theme.type.second,
                        color = Theme.colors.secondary,
                    )
                } else {
                    Loading(stringResource(R.string.transfer_starting), rail = Theme.size.none)
                }
            }
        }

        is ArchiveTask.Exported -> LaunchedEffect(current) {
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.archives", current.file)
            val send = Intent(Intent.ACTION_SEND)
                .setType("application/zip")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = ClipData.newRawUri(current.file.name, uri)
            context.startActivity(Intent.createChooser(send, resources.getString(R.string.export_share, current.title)))
            archives.dismiss()
        }

        is ArchiveTask.NeedsTrust -> Sheet(
            title = stringResource(R.string.import_trust_title),
            onDismiss = archives::dismiss,
            text = stringResource(R.string.import_trust_body, machineName(current.machineId)),
            buttons = {
                PillButton(stringResource(R.string.cancel), archives::dismiss, Modifier.weight(1f))
                PillButton(
                    stringResource(R.string.import_anyway),
                    onClick = {
                        archives.importAgain(current.machineId, machineName(current.machineId), current.choice.copy(trust = true))
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                )
            },
        ) {
            Sentences(current.reasons)
        }

        is ArchiveTask.NameTaken -> NameTakenSheet(current, machineName(current.machineId), archives)

        is ArchiveTask.Imported -> Sheet(
            title = stringResource(R.string.import_done, current.bot.name, machineName(current.bot.machineId)),
            onDismiss = archives::dismiss,
            buttons = {
                PillButton(stringResource(R.string.close), archives::dismiss, Modifier.weight(1f))
                PillButton(
                    stringResource(R.string.open),
                    onClick = {
                        archives.dismiss()
                        onOpenBot(current.bot)
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                )
            },
            content = if (current.notes.isEmpty()) null else ({ Sentences(current.notes) }),
        )

        is ArchiveTask.Failed -> Sheet(
            title = stringResource(if (current.export) R.string.export_failed else R.string.import_failed),
            onDismiss = archives::dismiss,
            buttons = { PillButton(stringResource(R.string.close), archives::dismiss, Modifier.weight(1f)) },
        ) {
            Text(current.problem, style = Theme.type.second, color = Theme.colors.danger)
        }
    }
}

/**
 * The machine has a bot of the archive's name. Under another name it comes
 * in beside that one; under the same name it replaces it, which deletes the
 * bot there and so is the one red button.
 */
@Composable
private fun NameTakenSheet(task: ArchiveTask.NameTaken, machine: String, archives: Archives) {
    var name by rememberSaveable(task.name) { mutableStateOf(task.name) }
    val replaces = name.trim() == task.name
    Sheet(
        title = stringResource(R.string.import_taken_title, task.name, machine),
        onDismiss = archives::dismiss,
        text = stringResource(R.string.import_taken_body),
        buttons = {
            PillButton(stringResource(R.string.cancel), archives::dismiss, Modifier.weight(1f))
            PillButton(
                stringResource(if (replaces) R.string.replace else R.string.import_bot),
                onClick = {
                    val choice = task.choice.copy(name = name.trim(), replace = replaces)
                    archives.importAgain(task.machineId, machine, choice)
                },
                Modifier.weight(1f),
                kind = if (replaces) ButtonKind.Danger else ButtonKind.Primary,
                enabled = name.isNotBlank(),
            )
        },
    ) {
        Field(
            value = name,
            onValueChange = { name = it },
            label = stringResource(R.string.bot_name),
            hint = stringResource(R.string.identifier_hint),
        )
    }
}

/** The hub's sentences for the user, one under the other; names and paths in them are marked as code. */
@Composable
private fun Sentences(sentences: List<String>) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        for (sentence in sentences) MarkdownText(sentence, style = Theme.type.second)
    }
}
