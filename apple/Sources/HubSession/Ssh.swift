#if os(macOS)
    import Foundation
    import MphantFFI

    // A machine reached through the system's own `ssh`, with the user's
    // configuration. The phones' bindings have no such way.
    extension HubSession {
        /// A machine whose hub is reached through `ssh <host>`; `login` as
        /// `sshAdd` gave it, or `nil` when the app has none.
        public convenience init(
            id: UUID, customName: String?, hubName: String? = nil, login: String?, host: String,
            device: Device, delegate: any HubSessionDelegate
        ) {
            self.init(
                id: id, customName: customName, hubName: hubName, login: nil, device: device,
                delegate: delegate)
            if let login { connectStored(login) { try connect(login: login, host: host) } }
        }

        /// Replaces the hub connection with one through `ssh <host>`.
        /// Afterwards all is as with any other machine. While `ssh` has
        /// something to ask, the state is `needsPerson`. A `check()` that
        /// fails throws a `HostError`.
        public func connect(login: String, host: String) throws {
            try connect(login: login, host: host) {
                .reached(route: .ssh, control: try await hostCheck(login: login, host: host))
            } dial: {
                try Hub.connectHost(login: login, host: host, device: device, observer: $0)
            }
        }
    }
#else
    import Foundation
    import MphantFFI

    // A machine reached by signing in to it over SSH, with an SSH of the
    // app's own. The Mac's bindings have no such way.
    extension HubSession {
        /// A machine whose hub is reached over SSH; `login` as `sshJoin` gave
        /// it, or `nil` when the keychain no longer holds one.
        public convenience init(
            id: UUID, customName: String?, login: String?, target: SshTarget, auth: SshAuth,
            device: Device, delegate: any HubSessionDelegate
        ) {
            self.init(
                id: id, customName: customName, login: nil, device: device, delegate: delegate)
            if let login {
                connectStored(login) { try connect(login: login, target: target, auth: auth) }
            }
        }

        /// Replaces the hub connection with one over SSH. Afterwards all is as
        /// with any other machine: reconnects, `check()`, conversations. A
        /// `check()` that fails throws an `SshError`.
        public func connect(login: String, target: SshTarget, auth: SshAuth) throws {
            try connect(login: login, host: target.host) {
                let control = try await sshCheck(login: login, target: target, auth: auth)
                return .reached(route: .ssh, control: control)
            } dial: {
                try Hub.newSsh(
                    login: login, target: target, auth: auth, device: device, observer: $0)
            }
        }
    }
#endif
