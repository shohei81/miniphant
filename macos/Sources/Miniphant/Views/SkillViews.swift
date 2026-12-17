import BotRules
import HubSession
import MphantFFI
import SwiftUI

/// The skills a bot may follow: every one on the machine, or those switched
/// on, as `BotConnectorsGroup` does for connectors.
struct BotSkillsGroup: View {
    let machine: HubSession
    /// The skills allowed by name; `nil` for every one, now and later.
    @Binding var allowed: [String]?
    var editable = true

    var body: some View {
        let skills = machine.skills ?? []
        SettingsGroup {
            SettingsRow(
                label: "All skills on “\(machine.name)”",
                detail: allowed == nil ? summary(of: skills) : nil
            ) {
                if editable {
                    Switch(
                        label: "All skills on “\(machine.name)”",
                        isOn: Binding(
                            get: { allowed == nil },
                            set: { allowed = SkillChoice.all($0, skills: skills.map(\.name)) }))
                }
            }
            if let allowed {
                rows(SkillChoice.rows(allowed: allowed, skills: skills.map(\.name)), skills: skills)
            }
        }
    }

    /// Rows, not a view of its own, so the group draws its lines between them.
    @ViewBuilder
    private func rows(_ rows: SkillChoice.Rows, skills: [SkillInfo]) -> some View {
        Group {
            ForEach(rows.chosen, id: \.self) { name in
                row(name, skills: skills)
            }
            ForEach(rows.missing, id: \.self) { name in
                SettingsRow(label: name, detail: "Not on “\(machine.name)”") {
                    toggle(name)
                }
            }
            if !rows.others.isEmpty {
                SettingsRow(label: "Others", detail: "It may not follow these")
                ForEach(rows.others, id: \.self) { name in
                    row(name, skills: skills)
                }
            }
        }
    }

    private func row(_ name: String, skills: [SkillInfo]) -> some View {
        SettingsRow(label: name, detail: skills.first { $0.name == name }?.description) {
            toggle(name)
        }
    }

    @ViewBuilder
    private func toggle(_ name: String) -> some View {
        if editable {
            Switch(
                label: name,
                isOn: Binding(
                    get: { SkillChoice.isOn(name, in: allowed) },
                    set: { allowed = SkillChoice.setting(name, on: $0, in: allowed) }))
        }
    }

    private func summary(of skills: [SkillInfo]) -> String {
        skills.isEmpty ? "No skills yet" : skills.map(\.name).joined(separator: ", ")
    }
}
