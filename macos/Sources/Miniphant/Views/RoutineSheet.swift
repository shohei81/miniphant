import MphantFFI
import SwiftUI

/// Adds a routine to a bot: what to do, and either a time of day with
/// optional weekdays or an interval.
struct RoutineSheet: View {
    let machine: MachineConnection
    let bot: Bot

    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @ViewState private var what = ""
    @ViewState private var timing = Timing.timeOfDay
    @ViewState private var time =
        Calendar.current.date(bySettingHour: 8, minute: 0, second: 0, of: Date()) ?? Date()
    @ViewState private var days: Set<Weekday> = []
    @ViewState private var interval = 30
    @ViewState private var unit = IntervalUnit.minutes
    @ViewState private var reportOnly = false
    @ViewState private var ends = false
    @ViewState private var lastDay = Date()
    @ViewState private var failure: String?
    @ViewState private var busy = false

    private enum Timing {
        case timeOfDay, interval
    }

    /// Weekdays as the hub names them.
    private enum Weekday: String, CaseIterable, Identifiable {
        case mon, tue, wed, thu, fri, sat, sun

        var id: String { rawValue }
        var label: String { rawValue.capitalized }
    }

    private enum IntervalUnit: String {
        case minutes = "m"
        case hours = "h"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New Routine for \(bot.title)")
                .font(.headline)

            Form {
                TextField("Name", text: $name, prompt: Text("a-z, 0-9 and -"))
                TextField(
                    "What", text: $what, prompt: Text("The instruction, in your words"),
                    axis: .vertical
                )
                .lineLimit(3...6)

                Picker("Runs", selection: $timing) {
                    Text("At a time of day").tag(Timing.timeOfDay)
                    Text("On an interval").tag(Timing.interval)
                }
                .pickerStyle(.segmented)

                switch timing {
                case .timeOfDay:
                    DatePicker("Time", selection: $time, displayedComponents: .hourAndMinute)
                    LabeledContent("Days") {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 4) {
                                ForEach(Weekday.allCases) { day in
                                    Toggle(day.label, isOn: selected(day))
                                        .toggleStyle(.button)
                                }
                            }
                            .controlSize(.small)
                            Text(
                                "Every day when none is chosen. The time is “\(machine.name)”'s own."
                            )
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        }
                    }
                case .interval:
                    LabeledContent("Every") {
                        HStack {
                            TextField("Interval", value: $interval, format: .number)
                                .labelsHidden()
                                .frame(width: 60)
                            Picker("Unit", selection: $unit) {
                                Text("minutes").tag(IntervalUnit.minutes)
                                Text("hours").tag(IntervalUnit.hours)
                            }
                            .labelsHidden()
                            .fixedSize()
                        }
                    }
                }

                LabeledContent("Report only") {
                    VStack(alignment: .leading, spacing: 4) {
                        Toggle("Report only", isOn: $reportOnly)
                            .labelsHidden()
                        Text("The bot changes nothing and only tells you what it found.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                Toggle("Ends", isOn: $ends)
                if ends {
                    DatePicker("Last day", selection: $lastDay, displayedComponents: .date)
                }
            }

            if let failure {
                Label(failure, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Add", action: add)
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || !isComplete)
            }
        }
        .padding(20)
        .frame(width: 480)
    }

    private var isComplete: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty
            && !what.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && (timing == .timeOfDay || interval > 0)
    }

    private func selected(_ day: Weekday) -> Binding<Bool> {
        Binding(
            get: { days.contains(day) },
            set: { isOn in
                if isOn { days.insert(day) } else { days.remove(day) }
            })
    }

    private var routine: Routine {
        // The hub reads plain digits; the user's calendar may not be Gregorian.
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        let clock = calendar.dateComponents([.hour, .minute], from: time)
        let day = calendar.dateComponents([.year, .month, .day], from: lastDay)
        return Routine(
            name: name.trimmingCharacters(in: .whitespaces),
            what: what.trimmingCharacters(in: .whitespacesAndNewlines),
            at: timing == .timeOfDay
                ? String(format: "%02d:%02d", clock.hour ?? 0, clock.minute ?? 0) : nil,
            days: timing == .timeOfDay
                ? Weekday.allCases.filter(days.contains).map(\.rawValue) : [],
            every: timing == .interval ? "\(interval)\(unit.rawValue)" : nil,
            report: reportOnly,
            until: ends
                ? String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
                : nil,
            // Derived by the hub; ignored when sending.
            schedule: "")
    }

    private func add() {
        busy = true
        Task {
            do {
                try await machine.setRoutine(routine, bot: bot.name)
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
