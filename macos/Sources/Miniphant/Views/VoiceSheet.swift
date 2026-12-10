import MphantFFI
import SwiftUI

/// The speech-to-speech model a machine's hub uses for voice calls.
struct VoiceSheet: View {
    let request: AppModel.VoiceSheetRequest

    /// The providers a hub knows by name, each with a model and a voice of
    /// its own to start from.
    private static let known = [
        VoiceSettings(engine: "xai", model: "grok-voice-latest", voice: "eve"),
        VoiceSettings(engine: "openai", model: "gpt-realtime-2.1", voice: "marin"),
    ]

    @Environment(\.dismiss) private var dismiss
    @ViewState private var engine = VoiceSheet.known[0].engine
    @ViewState private var modelName = VoiceSheet.known[0].model
    @ViewState private var voice = VoiceSheet.known[0].voice
    @ViewState private var apiKey = ""
    /// What the hub has now; `nil` while no voice model is chosen.
    @ViewState private var saved: VoiceSettings?
    @ViewState private var providers: [EngineChoice] = []
    @ViewState private var loading = true
    @ViewState private var busy = false
    @ViewState private var failure: String?

    private var machine: MachineConnection { request.machine }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Voice on “\(machine.name)”")
                .font(.headline)
            Text(
                "A voice call connects this Mac's microphone and speaker to a speech-to-speech model. The hub holds the connection to the provider and keeps its key."
            )
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            if request.forCall, saved == nil, !loading {
                Label(
                    "No voice model is chosen for this machine yet. Choose one to call its bots.",
                    systemImage: "phone.badge.plus"
                )
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
            }

            Form {
                Picker("Provider", selection: $engine) {
                    ForEach(Self.known, id: \.engine) { provider in
                        Text(label(provider.engine)).tag(provider.engine)
                    }
                    if let custom {
                        Section("Custom") {
                            Text(custom.engine).tag(custom.engine)
                        }
                    }
                }
                if let custom, engine == custom.engine {
                    // Set up by hand on the hub, with an address this sheet
                    // does not know; it is only shown.
                    LabeledContent("Model", value: custom.model)
                    LabeledContent("Voice", value: custom.voice)
                } else {
                    TextField("Model", text: $modelName, prompt: Text("The provider's name for it"))
                    TextField("Voice", text: $voice, prompt: Text("The provider's name for it"))
                    if isReady == false {
                        SecureField(
                            "API key", text: $apiKey,
                            prompt: Text("Goes to the hub's vault, not kept on this Mac"))
                    }
                }
            }
            .disabled(loading || busy)
            // A provider's models and voices are its own.
            .onChange(of: engine) { suggest() }

            if let custom, engine == custom.engine {
                Text(
                    "“\(custom.engine)” was set up in the hub's voice.toml. Choosing another provider here replaces it."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            if let failure {
                Label(failure, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }

            HStack {
                Button("Turn Off") { store(nil) }
                    .help("Choose no voice model; calls cannot be placed then")
                    .disabled(busy || loading || saved == nil)
                if loading || busy {
                    ProgressView()
                        .controlSize(.small)
                }
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Save") { store(edited) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy || loading || !isComplete || !isChanged)
            }
        }
        .padding(20)
        .frame(width: 520)
        .task { await load() }
    }

    // MARK: - State

    /// What the hub has, when it is a provider it does not know by name.
    private var custom: VoiceSettings? {
        guard let saved, !Self.known.contains(where: { $0.engine == saved.engine }) else {
            return nil
        }
        return saved
    }

    /// Whether the provider's key is stored; `nil` when the hub does not say.
    private var isReady: Bool? {
        providers.first { $0.name == engine }?.ready
    }

    private func label(_ engine: String) -> String {
        providers.first { $0.name == engine }?.ready == false
            ? "\(engine) — Needs an API key" : engine
    }

    private var edited: VoiceSettings {
        if let custom, engine == custom.engine { return custom }
        return VoiceSettings(
            engine: engine, model: modelName.trimmingCharacters(in: .whitespaces),
            voice: voice.trimmingCharacters(in: .whitespaces))
    }

    private var isComplete: Bool {
        !edited.model.isEmpty && !edited.voice.isEmpty
    }

    /// Nothing is sent to the hub unless something here differs from what it has.
    private var isChanged: Bool {
        edited != saved || !typedKey.isEmpty
    }

    private var typedKey: String {
        apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func suggest() {
        let fitting = saved?.engine == engine ? saved : Self.known.first { $0.engine == engine }
        guard let fitting else { return }
        modelName = fitting.model
        voice = fitting.voice
        apiKey = ""
    }

    private func load() async {
        do {
            providers = try await machine.engines().filter(\.provider)
            saved = try await machine.voice()
            if let saved {
                engine = saved.engine
                modelName = saved.model
                voice = saved.voice
            }
        } catch {
            failure = error.userMessage
        }
        loading = false
    }

    /// Stores a key typed here, then the choice; `nil` turns voice off. The
    /// hub's refusal is shown in its own words.
    private func store(_ choice: VoiceSettings?) {
        busy = true
        Task {
            do {
                if let choice {
                    if isReady == false, !typedKey.isEmpty {
                        // The provider's key is the vault secret named like it.
                        try await machine.setSecret(typedKey, named: choice.engine)
                        apiKey = ""
                    }
                    if choice != saved { try await machine.setVoice(choice) }
                } else {
                    try await machine.setVoice(nil)
                }
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
