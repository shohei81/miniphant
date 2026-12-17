import HubSession
import NotificationRules
import SwiftUI
import UIKit
import UserNotifications

/// Settings, a sheet of pushed pages with the same groups, tiles and
/// switches as the other apps. Changes apply at once.
struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ViewState private var permission: UNAuthorizationStatus?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x24) {
                    section("Appearance") {
                        HStack(spacing: Space.x8) {
                            ForEach(AppModel.ThemeChoice.allCases, id: \.self) { choice in
                                ThemeTile(choice: choice, selected: model.themeChoice == choice) {
                                    model.themeChoice = choice
                                }
                            }
                        }
                    }
                    section("Machines") {
                        SettingsGroup {
                            ForEach(model.machines) { machine in
                                NavigationLink {
                                    MachineSettings(model: model, machine: machine)
                                } label: {
                                    SettingsRow(label: machine.name, detail: machine.stateText) {
                                        Image(systemName: "chevron.right")
                                            .font(.system(size: 12, weight: .semibold))
                                            .foregroundStyle(Theme.tertiary)
                                    }
                                }
                                .buttonStyle(.plain)
                            }
                            SettingsRow(label: "Pair a machine", detail: nil) {
                                Button("Pair") { model.pairing = .init() }.buttonStyle(.pill)
                            }
                        }
                    }
                    section("Notifications") {
                        if permission == .denied {
                            HStack {
                                Text("Notifications are off for Miniphant in the system settings.")
                                    .font(.control).foregroundStyle(Theme.secondary)
                                Spacer(minLength: Space.x8)
                                Button("Open Settings", action: openSystemSettings).buttonStyle(.pill)
                            }
                        }
                        SettingsGroup {
                            ForEach(NotificationKind.allCases, id: \.self) { kind in
                                SettingsRow(label: kind.title, detail: kind.detail) {
                                    Toggle(
                                        kind.title,
                                        isOn: Binding(
                                            get: { model.notified.contains(kind) },
                                            set: { model.setNotified(kind, $0) })
                                    )
                                    .labelsHidden()
                                    .tint(Theme.ink)
                                }
                            }
                        }
                        Text(
                            "Notifications come while Miniphant runs. When iOS suspends it, they wait until it is opened again."
                        )
                        .font(.caption13).foregroundStyle(Theme.tertiary)
                    }
                    section("About") {
                        SettingsGroup {
                            SettingsRow(label: "Version", detail: nil) {
                                Text(Self.version).font(.control).foregroundStyle(Theme.secondary)
                            }
                        }
                    }
                }
                .padding(Space.x16)
            }
            .navigationTitle("Settings")
            .screen()
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task { permission = await model.notificationAuthorization() }
        }
        .tint(Theme.ink)
    }

    private static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "–"
    }

    private func openSystemSettings() {
        if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
            UIApplication.shared.open(url)
        }
    }

    private func section<Content: View>(_ label: String, @ViewBuilder content: () -> Content)
        -> some View
    {
        VStack(alignment: .leading, spacing: Space.x8) {
            Text(label).font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.ink)
            content()
        }
    }
}

/// A hairline card with radius 20 whose rows are split by hairlines. Each
/// row draws one under itself; the last one's falls outside and is cut off.
struct SettingsGroup<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .padding(.bottom, -Size.hairline)
            .clipShape(RoundedRectangle(cornerRadius: Radius.card))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.card).stroke(Theme.line, lineWidth: Size.hairline))
    }
}

/// A label, optionally a secondary line, and one control at the right.
struct SettingsRow<Control: View>: View {
    let label: String
    let detail: String?
    @ViewBuilder let control: Control

    var body: some View {
        HStack(spacing: Space.x12) {
            VStack(alignment: .leading, spacing: Space.x2) {
                Text(label).font(.content).foregroundStyle(Theme.ink)
                if let detail {
                    Text(detail).font(.caption13).foregroundStyle(Theme.secondary)
                }
            }
            Spacer(minLength: 0)
            control
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x10)
        .frame(minHeight: 56)
        .contentShape(Rectangle())
        .overlay(alignment: .bottom) { Hairline() }
    }
}

/// Light, Dark or System, each with a small picture of the app in it.
private struct ThemeTile: View {
    let choice: AppModel.ThemeChoice
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: Space.x8) {
                preview
                    .frame(height: 64)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                    .overlay(
                        RoundedRectangle(cornerRadius: Radius.control).stroke(
                            Theme.line, lineWidth: Size.hairline))
                Text(choice.title)
                    .font(selected ? .controlMedium : .control)
                    .foregroundStyle(Theme.ink)
            }
            .padding(Space.x8)
            .background(
                selected ? Theme.fillPressed : .clear, in: RoundedRectangle(cornerRadius: Radius.group)
            )
            .overlay(
                RoundedRectangle(cornerRadius: Radius.group).stroke(
                    selected ? Theme.ink : .clear, lineWidth: 1))
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder
    private var preview: some View {
        switch choice {
        case .light: Window().environment(\.colorScheme, .light)
        case .dark: Window().environment(\.colorScheme, .dark)
        case .system:
            HStack(spacing: 0) {
                Window().environment(\.colorScheme, .light)
                Window().environment(\.colorScheme, .dark)
            }
        }
    }

    /// The app in miniature: rows and a composer.
    private struct Window: View {
        var body: some View {
            VStack(alignment: .leading, spacing: Space.x4) {
                ForEach(0..<3, id: \.self) { _ in
                    Capsule().fill(Theme.fill).frame(height: 5)
                }
                Spacer(minLength: 0)
                RoundedRectangle(cornerRadius: 5).fill(Theme.raised).frame(height: 12)
                    .shadow(color: Theme.shadow, radius: 2)
            }
            .padding(Space.x6)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Theme.background)
        }
    }
}

/// One machine: its name, how it is reached, and pairing it again or
/// removing it.
private struct MachineSettings: View {
    let model: AppModel
    let machine: HubSession
    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @ViewState private var relay = ""
    @ViewState private var relayFailure: String?
    @ViewState private var confirmsRemove = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                field("Name", text: $name, placeholder: machine.hubName ?? "Machine") {
                    model.rename(machine, to: name)
                }
                VStack(alignment: .leading, spacing: Space.x6) {
                    field("Relay", text: $relay, placeholder: machine.hubRelay ?? "none") {
                        do {
                            try model.setRelay(machine, to: relay)
                            relayFailure = nil
                        } catch {
                            relayFailure = error.userMessage
                        }
                    }
                    Text(
                        "The hub uses \(machine.hubRelay ?? "no relay") and tells this phone when that changes. Give another one only if it moved while this phone could not hear it; leave empty to follow the hub."
                    )
                    .font(.caption13).foregroundStyle(Theme.secondary)
                    if let relayFailure { ErrorLine(text: relayFailure) }
                }
                SettingsGroup {
                    NavigationLink {
                        CheckView(machine: machine)
                    } label: {
                        SettingsRow(label: "Check connection", detail: machine.stateText) {
                            Image(systemName: "chevron.right")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Theme.tertiary)
                        }
                    }
                    .buttonStyle(.plain)
                    SettingsRow(label: "Pair again", detail: "Give this machine a new pairing link") {
                        Button("Pair") { model.pairing = .init(machine: machine.id) }
                            .buttonStyle(.pill)
                    }
                    SettingsRow(label: "Remove", detail: "This phone forgets the machine and its link") {
                        Button("Remove") { confirmsRemove = true }.buttonStyle(.pill)
                    }
                }
            }
            .padding(Space.x16)
        }
        .navigationTitle(machine.name)
        .screen()
        .onAppear {
            name = machine.customName ?? ""
            relay = machine.relay ?? ""
        }
        .confirmationDialog(
            "Remove \(machine.name)?", isPresented: $confirmsRemove, titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) {
                model.remove(machine)
                dismiss()
            }
        } message: {
            Text("Its pairing link is deleted from this phone. To end its access on the machine too, revoke this phone there in Settings › Devices.")
        }
    }

    private func field(
        _ label: String, text: Binding<String>, placeholder: String, commit: @escaping () -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: Space.x6) {
            Text(label).font(.caption13).foregroundStyle(Theme.secondary)
            TextField(placeholder, text: text)
                .font(.content)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .padding(.horizontal, Space.x12)
                .frame(minHeight: Size.button)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
                .onSubmit(commit)
        }
    }
}
