#if os(macOS)
    import MphantFFI

    extension Nearby {
        /// Asks the machine `peer` to let this Mac in, called `name` there.
        /// `own` is the machine with the hub on this Mac, if there is one:
        /// then the other machine's user can let both in to each other, as
        /// long as `own` is connected and under this app's control. Returns
        /// once the other machine shows the number.
        public func ask(
            _ peer: String, device: Device, name: String, own: HubSession?
        ) async throws -> Asking {
            let own = await own?.controlledHub
            return try await ask(peer: peer, device: device, name: name, own: own)
        }
    }
#endif
