package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DatePicker
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDefaults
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

    Page(
        top = { DetailBar(stringResource(R.string.new_routine_for, title ?: bot), onBack) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            Field(
                value = what,
                onValueChange = { what = it },
                label = stringResource(R.string.routine_what),
                hint = stringResource(R.string.routine_what_hint),
                singleLine = false,
                minLines = 3,
            )
            Field(
                value = name,
                onValueChange = { name = it },
                label = stringResource(R.string.routine_name),
                hint = stringResource(R.string.identifier_hint),
                // An identifier, typed as it is.
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                ),
            )

            Tabs(Schedule.entries, selected = schedule, onSelect = { schedule = it }) { stringResource(it.label) }
            when (schedule) {
                Schedule.TimeOfDay -> SettingsGroup(label = null) {
                    row {
                        SettingsRow(
                            stringResource(R.string.routine_time),
                            second = stringResource(R.string.routine_time_hint),
                        ) {
                            PillButton(clock(hour, minute), onClick = { pickingTime = true }, small = true)
                        }
                    }
                    row {
                        Column(
                            Modifier.padding(horizontal = Theme.space.x14, vertical = Theme.space.x12),
                            verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
                        ) {
                            val locale = LocalLocale.current.platformLocale
                            FlowRow(
                                // The first label, not the fill behind it, stands on the rail of the hint below.
                                Modifier.offset(x = -Theme.space.x14),
                                horizontalArrangement = Arrangement.spacedBy(Theme.space.x2),
                                verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
                            ) {
                                for ((index, day) in weekdays.withIndex()) {
                                    Chip(
                                        DayOfWeek.of(index + 1).getDisplayName(TextStyle.SHORT, locale),
                                        selected = day in days,
                                        onClick = { days = if (day in days) days - day else days + day },
                                        role = Role.Checkbox,
                                    )
                                }
                            }
                            Text(
                                stringResource(R.string.routine_days_hint),
                                style = Theme.type.label,
                                color = Theme.colors.secondary,
                            )
                        }
                    }
                }

                Schedule.Interval -> Row(
                    horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
                    verticalAlignment = Alignment.Bottom,
                ) {
                    Field(
                        value = amount,
                        onValueChange = { amount = it },
                        label = stringResource(R.string.routine_every),
                        modifier = Modifier.width(Theme.size.amountField),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    Tabs(
                        IntervalUnit.entries,
                        selected = unit,
                        onSelect = { unit = it },
                        Modifier.padding(bottom = Theme.space.x8),
                    ) { stringResource(it.label) }
                }
            }

            SettingsGroup(label = null) {
                row {
                    SettingsRow(
                        stringResource(R.string.routine_report),
                        // The whole line flips the switch, not just the switch itself.
                        Modifier.toggleable(report, role = Role.Switch, onValueChange = { report = it }),
                        second = stringResource(R.string.routine_report_hint),
                    ) {
                        Toggle(report)
                    }
                }
                row {
                    SettingsRow(
                        stringResource(R.string.routine_last_day),
                        second = stringResource(R.string.routine_last_day_hint),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                            if (until != null) {
                                PillButton(stringResource(R.string.clear), onClick = { until = null }, small = true)
                            }
                            PillButton(
                                until ?: stringResource(R.string.routine_no_last_day),
                                onClick = { pickingDay = true },
                                small = true,
                            )
                        }
                    }
                }
            }

            if (machine.readOnly) FormText(stringResource(R.string.read_only))
            PillButton(
                stringResource(R.string.add_routine),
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
                Modifier.fillMaxWidth(),
                kind = ButtonKind.Primary,
                enabled = machine.controllable && !commands.busy && name.isNotBlank() && what.isNotBlank(),
            )
        }
    }

    if (pickingTime) {
        val picked = rememberTimePickerState(initialHour = hour, initialMinute = minute, is24Hour = true)
        Sheet(
            title = stringResource(R.string.routine_time),
            onDismiss = { pickingTime = false },
            text = stringResource(R.string.routine_time_hint),
            flush = true,
            buttons = {
                PillButton(stringResource(R.string.cancel), onClick = { pickingTime = false }, Modifier.weight(1f))
                PillButton(
                    stringResource(android.R.string.ok),
                    onClick = {
                        hour = picked.hour
                        minute = picked.minute
                        pickingTime = false
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                )
            },
        ) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                // The dial is the one surface Material would leave unseen on the background.
                TimePicker(picked, colors = TimePickerDefaults.colors(clockDialColor = Theme.colors.fill))
            }
        }
    }
    if (pickingDay) {
        val picked = rememberDatePickerState()
        Sheet(
            title = stringResource(R.string.routine_last_day),
            onDismiss = { pickingDay = false },
            text = stringResource(R.string.routine_last_day_hint),
            flush = true,
            buttons = {
                PillButton(stringResource(R.string.cancel), onClick = { pickingDay = false }, Modifier.weight(1f))
                PillButton(
                    stringResource(android.R.string.ok),
                    onClick = {
                        // The picker reports the chosen day as midnight UTC.
                        until = picked.selectedDateMillis?.let {
                            Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()
                        }
                        pickingDay = false
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                    enabled = picked.selectedDateMillis != null,
                )
            },
        ) {
            DatePicker(picked, title = null, headline = null, showModeToggle = false)
        }
    }
}

/** A time of day the way the hub reads and prints it. */
private fun clock(hour: Int, minute: Int): String = "%02d:%02d".format(Locale.ROOT, hour, minute)
