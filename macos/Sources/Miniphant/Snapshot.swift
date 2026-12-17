#if DEBUG
    import AppKit
    import SessionRules

    /// Test-only, absent from release builds: pictures of the main window
    /// without Screen Recording. With `MPHANT_SNAPSHOT_DIR` set, the window's
    /// content is drawn into a PNG there after launch and after each change
    /// of what it shows, and the app steps once through the Sessions tab's
    /// first session, the Bots tab's first bot, its page and its sheet, the
    /// inbox and the settings.
    /// `MPHANT_SNAPSHOT_APPEARANCE=light|dark` forces the appearance, and
    /// `MPHANT_SNAPSHOT_LINK` pairs a machine when there is none, and
    /// `MPHANT_SNAPSHOT_SIZE=<width>x<height>` sizes the window, and
    /// `MPHANT_SNAPSHOT_SEND=<prompt>` sends it from New session as a first
    /// message to Claude Code in the first folder offered, then opens a shell
    /// there, and logs which session ends up selected. With
    /// `MPHANT_SNAPSHOT_CHECK` set, each machine's connection check is drawn
    /// too, from its sheet.
    @MainActor
    enum Snapshot {
        private static let environment = ProcessInfo.processInfo.environment
        private static let directory = environment["MPHANT_SNAPSHOT_DIR"].map(
            URL.init(fileURLWithPath:))
        private static var count = 0

        /// The forced appearance, if any.
        static var appearance: NSAppearance? {
            switch environment["MPHANT_SNAPSHOT_APPEARANCE"] {
            case "light": NSAppearance(named: .aqua)
            case "dark": NSAppearance(named: .darkAqua)
            default: nil
            }
        }

        /// Draws the main window, or the sheet over it, once what it shows
        /// has settled.
        static func take(_ label: String, sheet: Bool = false) {
            guard let directory else { return }
            Task {
                try? await Task.sleep(for: .seconds(1.5))
                let window = sheet ? MiniphantApp.window?.attachedSheet : MiniphantApp.window
                guard let view = window?.contentView else { return }
                guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
                    return
                }
                view.cacheDisplay(in: view.bounds, to: rep)
                count += 1
                let mode = environment["MPHANT_SNAPSHOT_APPEARANCE"] ?? "system"
                let url = directory.appendingPathComponent(
                    String(format: "mac-%02d-%@-%@.png", count, label, mode))
                try? FileManager.default.createDirectory(
                    at: directory, withIntermediateDirectories: true)
                try? rep.representation(using: .png, properties: [:])?.write(to: url)
            }
        }

        /// Steps through the main views once machines have had time to connect.
        static func tour(_ model: AppModel) {
            guard directory != nil else { return }
            // A machine to show, paired by the app itself so that its own
            // pairing link lands in the snapshot directory, not the Keychain.
            if let link = environment["MPHANT_SNAPSHOT_LINK"] {
                if let unlinked = model.machines.first(where: {
                    PairingStore.link(for: $0.id) == nil
                }) {
                    try? model.repair(unlinked, link: link)
                } else if model.machines.isEmpty {
                    _ = try? model.addMachine(link: link, name: nil)
                }
            }
            Task {
                if let size = environment["MPHANT_SNAPSHOT_SIZE"]?.split(separator: "x")
                    .compactMap({ Double($0) }), size.count == 2
                {
                    try? await Task.sleep(for: .seconds(1))
                    MiniphantApp.window?.setContentSize(NSSize(width: size[0], height: size[1]))
                }
                try? await Task.sleep(for: .seconds(6))
                model.selectSession(offset: 1)
                try? await Task.sleep(for: .seconds(3))
                // The session's right pane on each of its tabs.
                if let ref = model.session {
                    for tab in PaneTab.allCases {
                        model.updatePane(of: ref) {
                            $0.open = true
                            $0.tab = tab
                        }
                        take("pane-\(tab.rawValue)")
                        try? await Task.sleep(for: .seconds(3))
                    }
                    model.updatePane(of: ref) { $0.open = false }
                }
                if let machine = model.machines.first(where: { !$0.bots.isEmpty }),
                    let bot = machine.bots.first
                {
                    model.bot = BotRef(machine: machine.id, bot: bot.name)
                }
                model.show(.bots)
                try? await Task.sleep(for: .seconds(3))
                // Its page, then the sheet that changes it.
                if let ref = model.bot {
                    model.botPage = ref
                    take("bot-page")
                    try? await Task.sleep(for: .seconds(3))
                    model.botSheet = .edit(ref)
                    try? await Task.sleep(for: .seconds(2))
                    take("bot-sheet", sheet: true)
                    try? await Task.sleep(for: .seconds(2))
                    model.botSheet = nil
                    model.botPage = nil
                    try? await Task.sleep(for: .seconds(1))
                }
                model.show(.inbox)
                try? await Task.sleep(for: .seconds(3))
                // A new session, with nothing said yet.
                model.newSession = true
                take("new-session")
                try? await Task.sleep(for: .seconds(3))
                if let prompt = environment["MPHANT_SNAPSHOT_SEND"] {
                    await firstSend(model, prompt: prompt)
                }
                if environment["MPHANT_SNAPSHOT_CHECK"] != nil {
                    model.newSession = false
                    for machine in model.machines where !machine.isLocal {
                        model.checking = machine
                        // Long enough for a direct attempt to time out.
                        try? await Task.sleep(for: .seconds(14))
                        take("check", sheet: true)
                        try? await Task.sleep(for: .seconds(2))
                        model.checking = nil
                        try? await Task.sleep(for: .seconds(1))
                    }
                }
                for page in AppModel.SettingsPage.allCases {
                    model.settings = page
                    take("settings-\(page.rawValue)")
                    try? await Task.sleep(for: .seconds(3))
                }
                NSApp.terminate(nil)
            }
        }

        private static func firstSend(_ model: AppModel, prompt: String) async {
            guard let machine = model.machinesForNewSession.first,
                let folder = model.sessionFolders(on: machine).first
            else {
                print("snapshot: no machine or folder for a new session")
                return
            }
            do {
                try await model.openSession(
                    on: machine, in: folder, harness: "claude", prompt: prompt)
                try? await Task.sleep(for: .seconds(4))
                let listed = model.session.map { ref in
                    machine.sessions.contains { $0.id == ref.session }
                }
                print(
                    "snapshot: first send selected \(model.session?.session ?? "nothing"),",
                    "listed \(listed ?? false), new session sheet \(model.newSession)")
                take("first-send")
                try? await Task.sleep(for: .seconds(3))
                let before = machine.sessions.count
                try await model.openSession(on: machine, in: folder, harness: nil, prompt: nil)
                try? await Task.sleep(for: .seconds(4))
                print(
                    "snapshot: shell opened, sessions \(before) → \(machine.sessions.count),",
                    "selected \(model.session?.session ?? "nothing")")
                take("shell")
                try? await Task.sleep(for: .seconds(3))
            } catch {
                print("snapshot: first send failed: \(error)")
            }
        }
    }
#endif
