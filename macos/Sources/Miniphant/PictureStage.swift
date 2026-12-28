#if PICTURES
    import AppKit
    import LayoutRules
    import MphantFFI
    import SwiftUI

    /// Works the app for scripts/pictures and takes a picture of its window,
    /// which nobody sees meanwhile: it lies below the desktop. In no build but
    /// that script's. Each line it reads is a step; it answers `ok`, or what is
    /// wrong.
    struct PictureStage: NSViewRepresentable {
        let model: AppModel

        func makeNSView(context: Context) -> Stage {
            Photographer.looksUsed()
            return Stage(model: model)
        }
        func updateNSView(_ stage: Stage, context: Context) {}

        final class Stage: NSView {
            private let model: AppModel
            private var started = false

            init(model: AppModel) {
                self.model = model
                super.init(frame: .zero)
            }

            @available(*, unavailable)
            required init?(coder: NSCoder) { fatalError() }

            override func viewDidMoveToWindow() {
                guard let window, !started else { return }
                started = true
                window.level = .init(Int(CGWindowLevelForKey(.desktopWindow)) - 1)
                window.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
                window.ignoresMouseEvents = true
                window.animationBehavior = .none
                let photographer = Photographer(model: model, window: window)
                Task { await photographer.work() }
            }
        }
    }

    @MainActor
    private final class Photographer {
        struct Wrong: Error { let text: String }

        private let model: AppModel
        private let window: NSWindow
        private var code: NSView?
        private var desk: DeskModel { model.desk }

        init(model: AppModel, window: NSWindow) {
            self.model = model
            self.window = window
        }

        /// The window looks as one the user works in, though another app has
        /// the keyboard.
        static func looksUsed() {
            let yes: @convention(block) (AnyObject) -> Bool = { _ in true }
            let seen: @convention(block) (AnyObject) -> UInt = { _ in
                NSWindow.OcclusionState.visible.rawValue
            }
            let key: @convention(block) (AnyObject) -> NSWindow? = { _ in
                MainActor.assumeIsolated { MiniphantApp.window }
            }
            for (type, name, answer): (AnyClass, String, Any) in [
                (NSWindow.self, "isKeyWindow", yes),
                (NSWindow.self, "isMainWindow", yes), (NSApplication.self, "isActive", yes),
                // What its buttons go by.
                (NSWindow.self, "_hasActiveAppearance", yes),
                (NSWindow.self, "hasMainAppearance", yes),
                (NSWindow.self, "hasKeyAppearance", yes),
                (NSWindow.self, "_hasActiveControls", yes),
                (NSWindow.self, "occlusionState", seen), (NSApplication.self, "keyWindow", key),
            ] {
                guard let method = class_getInstanceMethod(type, NSSelectorFromString(name)) else {
                    continue
                }
                method_setImplementation(method, imp_implementationWithBlock(answer))
            }
        }

        func work() async {
            // Its buttons have their colours, and what is on show counts as seen.
            window.becomeKey()
            window.becomeMain()
            window.contentView?.superview?.perform(NSSelectorFromString("_updateButtonState"))
            NotificationCenter.default.post(
                name: NSWindow.didChangeOcclusionStateNotification, object: window)
            do {
                for try await line in FileHandle.standardInput.bytes.lines {
                    do {
                        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
                        try await step(parts[0], parts.count > 1 ? parts[1] : "")
                        print("ok")
                    } catch let wrong as Wrong {
                        print(wrong.text)
                    }
                    fflush(stdout)
                }
            } catch {}
            NSApp.terminate(nil)
        }

        private func step(_ name: String, _ rest: String) async throws {
            switch name {
            case "login": try model.connect(login: rest)
            case "link":
                desk.addMachine(link: rest)
                // A list that came by itself takes nothing at once.
                try await Task.sleep(for: .seconds(1))
                try await step(
                    "pick",
                    model.language.resolved.t("Connect with this link", "このリンクで接続"))
            case "size":
                let sides = rest.split(separator: " ").compactMap { Double($0) }
                window.setContentSize(CGSize(width: sides[0], height: sides[1]))
            case "set":
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                desk.set(parts[0], .text(parts[1]))
            case "open": desk.open(try await session(rest))
            case "beside": desk.click(.session(session: try await session(rest).desk, split: true))
            case "run": desk.run(rest)
            case "key":
                let (text, code, flags) = try Self.key(rest).orWrong("no key \(rest)")
                for type in [NSEvent.EventType.keyDown, .keyUp] {
                    let event = NSEvent.keyEvent(
                        with: type, location: .zero, modifierFlags: flags,
                        timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil, characters: text,
                        charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)
                    NSApp.postEvent(event!, atStart: false)
                }
                try await Task.sleep(for: .milliseconds(300))
            case "write":
                (window.firstResponder as? NSTextView)?.insertText(
                    rest, replacementRange: NSRange(location: NSNotFound, length: 0))
            case "send": desk.click(.send(window: try focused().id))
            case "pick":
                try await until("\(rest) to pick") { row(rest) != nil }
                desk.click(.pick(index: row(rest)!))
            case "divide":
                let parts = rest.split(separator: " ")
                desk.click(
                    .divider(id: desk.shown.dividers[Int(parts[0])!].id, ratio: Double(parts[1])!))
            case "steps":
                // What the agent did is unfolded, and a step with this in it opened.
                let window = try focused()
                let ref = try window.view.session.flatMap(SessionRef.init).orWrong("no session")
                let done = model.machine(id: ref.machine)?.sessionChat(for: ref.session).messages
                    .filter { $0.step != nil }
                desk.click(
                    .block(
                        window: window.id, seq: try (done?.first).orWrong("no steps").seq,
                        fold: true))
                if !rest.isEmpty {
                    let step = done?.first { "\($0.step!)".contains(rest) }
                    desk.click(
                        .step(
                            window: window.id, seq: try step.orWrong("no step \(rest)").seq,
                            open: true))
                }
            case "until": try await until(rest) { "\(desk.shown)".contains(rest) }
            case "shown": print(desk.shown)
            case "wait": try await Task.sleep(for: .milliseconds(Int(rest)!))
            case "code": try lay(code: rest)
            case "shot": try await shoot(URL(filePath: rest))
            default: throw Wrong(text: "no step \(name)")
            }
        }

        /// `esc`, `i` or `cmd+shift+p`, as a keyboard of the United States has it.
        private static func key(_ name: String) -> (String, UInt16, NSEvent.ModifierFlags)? {
            let parts = name.split(separator: "+").map(String.init)
            let all: [String: NSEvent.ModifierFlags] = [
                "cmd": .command, "ctrl": .control, "opt": .option, "shift": .shift,
            ]
            let flags = parts.dropLast().compactMap { all[$0] }
            guard let key = parts.last, flags.count == parts.count - 1 else { return nil }
            let named: [String: (String, UInt16)] = [
                "esc": ("\u{1b}", 53), "enter": ("\r", 36), "tab": ("\t", 48),
                "delete": ("\u{7f}", 51), "f1": ("\u{f704}", 122), "left": ("\u{f702}", 123),
                "right": ("\u{f703}", 124), "down": ("\u{f701}", 125), "up": ("\u{f700}", 126),
            ]
            let letters = Array("asdfhgzxcv\u{0}bqweryt123465=97-80]ou[ip\u{0}lj'k;\\,/nm.")
            let union = NSEvent.ModifierFlags(flags)
            if let (text, code) = named[key] {
                let own: NSEvent.ModifierFlags = code > 100 ? [.function] : []
                return (text, code, union.union(own))
            }
            guard key.count == 1, let code = letters.firstIndex(of: Character(key)) else { return nil }
            let text = union.contains(.shift) ? key.uppercased() : key
            return (text, UInt16(code), union)
        }

        private func until(_ what: String, _ isSo: () -> Bool) async throws {
            for _ in 0..<150 {
                if isSo() { return }
                try await Task.sleep(for: .milliseconds(100))
            }
            throw Wrong(text: "never: \(what); there is \(desk.shown)")
        }

        private func focused() throws -> DeskWindow {
            try desk.shown.windows.first(where: \.focused).orWrong("no window")
        }

        /// By what it is about; a shell by its folder.
        private func session(_ title: String) async throws -> SessionRef {
            var found: SessionRef?
            try await until("the session \(title)") {
                for machine in model.machines {
                    for one in machine.sessions where (one.title ?? one.name) == title {
                        found = SessionRef(machine: machine.id, session: one.id)
                    }
                }
                return found != nil
            }
            return found!
        }

        private func row(_ text: String) -> UInt32? {
            desk.shown.picker?.rows.firstIndex { "\($0)".contains(text) }.map(UInt32.init)
        }

        /// Lays the sheet that has a code over itself with this one, as nobody
        /// is to scan the real one from a picture. Without one it is taken away.
        private func lay(code link: String) throws {
            code?.removeFromSuperview()
            code = nil
            guard !link.isEmpty, case .invite(var sheet) = desk.shown.sheet,
                let content = window.contentView
            else { return }
            sheet.state = .waiting(link: link, until: .max)
            let view = NSHostingView(
                rootView: Themed {
                    InviteSheetView(
                        sheet: sheet, isThisMac: true, room: content.bounds.height
                    ) { _ in }
                        // The shadow is there already.
                        .clipShape(RoundedRectangle(cornerRadius: Radius.panel))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .ignoresSafeArea()
                }
                .environment(\.appLanguage, model.language.resolved))
            view.frame = content.bounds
            content.addSubview(view)
            code = view
        }

        /// The window as the window server has it, terminals and buttons and
        /// all, without its shadow.
        private func shoot(_ file: URL) async throws {
            typealias Make =
                @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
            let found = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage")
            let make = unsafeBitCast(try found.orWrong("no way to take one"), to: Make.self)
            let (thisWindow, frameless, allPixels): (UInt32, UInt32, UInt32) = (1 << 3, 1, 1 << 3)
            let image = try make(
                .null, thisWindow, UInt32(window.windowNumber), frameless | allPixels
            ).orWrong("no picture").takeRetainedValue()
            guard image.width == Int(window.frame.width) * 2 else {
                throw Wrong(text: "a display with two pixels a point has to be there")
            }
            let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
            try data.orWrong("no PNG").write(to: file)
        }
    }

    extension Optional {
        fileprivate func orWrong(_ text: String) throws -> Wrapped {
            guard let self else { throw Photographer.Wrong(text: text) }
            return self
        }
    }
#endif
