#if os(macOS)
    import MphantFFI

    /// What `Circle` does over the connection of one machine for the app that
    /// shows a code, or runs on the computer that is asked.
    extension HubSession {
        /// What the device that used the code `ticket` proved of itself, when
        /// the user is to say whether it is theirs. Call it once for each
        /// `DeviceAdded`.
        public func newcomer(with ticket: UInt64, in circle: Circle) -> Newcomer? {
            guard let hub = try? liveHub() else { return nil }
            return circle.asks(hub: hub, ticket: ticket)
        }

        /// The device that used the code `ticket` is the user's.
        public func joins(_ circle: Circle, with ticket: UInt64) async throws {
            try await circle.joins(hub: liveHub(), ticket: ticket)
        }

        /// The machine that asks here (`wantsIn`) is the user's, in place of
        /// `answer(ask:_:)`.
        public func letIn(ask: UInt64, to circle: Circle) async throws {
            try await circle.letsIn(hub: liveHub(), ask: ask)
        }

        /// Has the hub on this computer trust the user's devices anew, and
        /// nobody else.
        public func startOver(with circle: Circle) async throws {
            try await circle.startOver(hub: liveHub())
        }
    }
#endif
