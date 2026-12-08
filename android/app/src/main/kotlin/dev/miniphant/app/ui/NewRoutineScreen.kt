package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLocale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import java.time.DayOfWeek
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.TextStyle
import java.util.Locale
import uniffi.mphant_ffi.Routine

/** The two ways a routine can be scheduled; the hub takes exactly one. */
private enum class Schedule(@param:StringRes val label: Int) {
    TimeOfDay(R.string.routine_at),
    Interval(R.string.routine_interval),
}

/** [suffix] is how the hub writes the unit, as in `30m`. */
private enum class IntervalUnit(@param:StringRes val label: Int, val suffix: String) {
    Minutes(R.string.minutes, "m"),
    Hours(R.string.hours, "h"),
}

/** The hub's names for the days of the week, Monday first. */
private val weekdays = listOf("mon", "tue", "wed", "thu", "fri", "sat", "sun")

/** Adds a routine to a bot. The hub checks the fields; what it refuses, it explains. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewRoutineScreen(
    hubs: HubRepository,
    machine: MachineState?,
    bot: String,
    onDone: () -> Unit,
    onBack: () -> Unit,
) {
    val title = machine?.bots?.find { it.name == bot }?.title
    if (machine == null || (title == null && machine.bots != null)) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    var name by rememberSaveable { mutableStateOf("") }
    var what by rememberSaveable { mutableStateOf("") }
    var schedule by rememberSaveable { mutableStateOf(Schedule.TimeOfDay) }
    var hour by rememberSaveable { mutableIntStateOf(8) }
    var minute by rememberSaveable { mutableIntStateOf(0) }
    var days by rememberSaveable { mutableStateOf(listOf<String>()) }
    var amount by rememberSaveable { mutableStateOf("30") }
    var unit by rememberSaveable { mutableStateOf(IntervalUnit.Minutes) }
    var report by rememberSaveable { mutableStateOf(false) }
    var until by rememberSaveable { mutableStateOf<String?>(null) }
    var pickingTime by rememberSaveable { mutableStateOf(false) }
    var pickingDay by rememberSaveable { mutableStateOf(false) }

    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.new_routine_for, title ?: bot)) },
                navigationIcon = { BackButton(onBack) },
            )
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedTextField(
                value = what,
                onValueChange = { what = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.routine_what)) },
                supportingText = { Text(stringResource(R.string.routine_what_hint)) },
                minLines = 3,
            )
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.routine_name)) },
                supportingText = { Text(stringResource(R.string.identifier_hint)) },
                // An identifier, typed as it is.
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                ),
                singleLine = true,
            )

            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                for (entry in Schedule.entries) {
                    SegmentedButton(
                        selected = entry == schedule,
                        onClick = { schedule = entry },
                        shape = SegmentedButtonDefaults.itemShape(entry.ordinal, Schedule.entries.size),
                    ) {
                        Text(stringResource(entry.label))
                    }
                }
            }
            when (schedule) {
                Schedule.TimeOfDay -> {
                    Setting(stringResource(R.string.routine_time), stringResource(R.string.routine_time_hint)) {
                        OutlinedButton(onClick = { pickingTime = true }) { Text(clock(hour, minute)) }
                    }
                    Column {
                        val locale = LocalLocale.current.platformLocale
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for ((index, day) in weekdays.withIndex()) {
                                FilterChip(
                                    selected = day in days,
                                    onClick = { days = if (day in days) days - day else days + day },
                                    label = {
                                        Text(DayOfWeek.of(index + 1).getDisplayName(TextStyle.SHORT, locale))
                                    },
                                )
                            }
                        }
                        Hint(stringResource(R.string.routine_days_hint))
                    }
                }

                Schedule.Interval -> Row(
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedTextField(
                        value = amount,
                        onValueChange = { amount = it },
                        modifier = Modifier.width(96.dp),
                        label = { Text(stringResource(R.string.routine_every)) },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                    )
                    SingleChoiceSegmentedButtonRow(Modifier.weight(1f)) {
                        for (entry in IntervalUnit.entries) {
                            SegmentedButton(
                                selected = entry == unit,
                                onClick = { unit = entry },
                                shape = SegmentedButtonDefaults.itemShape(entry.ordinal, IntervalUnit.entries.size),
                            ) {
                                Text(stringResource(entry.label))
                            }
                        }
                    }
                }
            }

            Setting(
                stringResource(R.string.routine_report),
                stringResource(R.string.routine_report_hint),
                // The whole line flips the switch, not just the switch itself.
                Modifier.toggleable(report, role = Role.Switch, onValueChange = { report = it }),
            ) {
                Switch(checked = report, onCheckedChange = null)
            }
            Setting(stringResource(R.string.routine_last_day), stringResource(R.string.routine_last_day_hint)) {
                if (until != null) {
                    TextButton(onClick = { until = null }) { Text(stringResource(R.string.clear)) }
                }
                OutlinedButton(onClick = { pickingDay = true }) {
                    Text(until ?: stringResource(R.string.routine_no_last_day))
                }
            }

            if (machine.readOnly) ReadOnlyLine()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                Button(
                    onClick = {
                        val timed = schedule == Schedule.TimeOfDay
                        val routine = Routine(
                            name = name.trim(),
                            what = what.trim(),
                            at = if (timed) clock(hour, minute) else null,
                            days = if (timed) weekdays.filter { it in days } else emptyList(),
                            every = if (timed) null else amount.trim() + unit.suffix,
                            report = report,
                            until = until,
                            // Derived by the hub; it ignores what a client sends here.
                            schedule = "",
                        )
                        commands.send {
                            hubs.setRoutine(BotKey(machine.id, bot), routine)
                            onDone()
                        }
                    },
                    enabled = machine.controllable && !commands.busy && name.isNotBlank() && what.isNotBlank(),
                ) {
                    Text(stringResource(R.string.add_routine))
                }
            }
        }
    }

    if (pickingTime) {
        val picked = rememberTimePickerState(initialHour = hour, initialMinute = minute, is24Hour = true)
        TimePickerDialog(
            onDismissRequest = { pickingTime = false },
            confirmButton = {
                TextButton(
                    onClick = {
                        hour = picked.hour
                        minute = picked.minute
                        pickingTime = false
                    },
                ) {
                    Text(stringResource(android.R.string.ok))
                }
            },
            title = { Text(stringResource(R.string.routine_time_hint)) },
            dismissButton = {
                TextButton(onClick = { pickingTime = false }) { Text(stringResource(R.string.cancel)) }
            },
        ) {
            TimePicker(picked)
        }
    }
    if (pickingDay) {
        val picked = rememberDatePickerState()
        DatePickerDialog(
            onDismissRequest = { pickingDay = false },
            confirmButton = {
                TextButton(
                    onClick = {
                        // The picker reports the chosen day as midnight UTC.
                        until = picked.selectedDateMillis?.let {
                            Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()
                        }
                        pickingDay = false
                    },
                    enabled = picked.selectedDateMillis != null,
                ) {
                    Text(stringResource(android.R.string.ok))
                }
            },
            dismissButton = {
                TextButton(onClick = { pickingDay = false }) { Text(stringResource(R.string.cancel)) }
            },
        ) {
            DatePicker(picked)
        }
    }
}

/** A time of day the way the hub reads and prints it. */
private fun clock(hour: Int, minute: Int): String = "%02d:%02d".format(Locale.ROOT, hour, minute)

/** A labelled control on one line, with its explanation underneath the label. */
@Composable
private fun Setting(
    label: String,
    hint: String,
    modifier: Modifier = Modifier,
    control: @Composable () -> Unit,
) {
    Row(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
            Hint(hint)
        }
        control()
    }
}

@Composable
private fun Hint(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
