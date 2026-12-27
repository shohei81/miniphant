import MphantFFI

// Each app's bindings have only its own way to show a terminal: the Mac runs
// libghostty, the phone draws the text itself. Either goes on by itself after
// a lost connection, and ends with the machine's pairing: make a new one
// after `onReset`.
extension HubSession {
    #if os(macOS)
        /// Serves the session's terminal to a libghostty surface, which runs
        /// `mph attach --pipe` with the pipe's path. `dark`: terminals are
        /// shown light on dark. `follows`: it takes the surface's size, as it is
        /// on show. `listener` is called on a background thread.
        public func terminalPipe(
            session: String, dark: Bool, follows: Bool, listener: any TerminalPipeListener
        ) throws -> TerminalPipe {
            try liveHub().terminalPipe(
                session: session, dark: dark, follows: follows, listener: listener)
        }
    #else
        /// Shows the session's terminal as styled text. With a `size` the
        /// terminal takes it from whichever device had its own; without one
        /// it is shown at the size it has, in `colors`. `listener` is called on a
        /// background thread.
        public func liveScreen(
            session: String, size: ScreenSize?, colors: TerminalColors,
            listener: any LiveScreenListener
        ) throws -> LiveScreen {
            try liveHub().liveScreen(
                session: session, size: size, colors: colors, listener: listener)
        }
    #endif
}
