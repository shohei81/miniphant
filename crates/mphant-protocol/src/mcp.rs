//! What the hub's two MCP servers say alike: `mph mcp` on a harness's
//! standard streams, and the hub's own Streamable HTTP endpoint for remote
//! agents (`docs/remote-mcp.md`). Both offer one bot's tools, judged by the
//! hub; only the transport differs.

/// The server's name in `initialize`.
pub const SERVER_NAME: &str = "miniphant";

/// The server's title in `initialize`.
pub const SERVER_TITLE: &str = "Miniphant";

/// The MCP revisions both servers speak, newest first. Their use of them is
/// the same in each: tools, without pagination or change notices.
pub const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// JSON-RPC's error codes.
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

pub const INSTRUCTIONS: &str = "Miniphant's tools for this bot. Calls that send, share, post or \
    delete wait until the user approves them on one of their devices, which can take \
    minutes; wait for the result. A call that is denied or refused is final: do not try \
    to reach the same end another way.";

/// What a progress notification says while a call waits.
pub const WAITING: &str = "Waiting for Miniphant, or for the user's approval";

/// The revision to speak: the client's if the server knows it, else the
/// newest it knows, which the client may then refuse.
pub fn version(wanted: Option<&str>) -> &'static str {
    VERSIONS
        .iter()
        .find(|&&v| Some(v) == wanted)
        .unwrap_or(&VERSIONS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_the_clients_revision_when_it_knows_it() {
        assert_eq!(version(Some("2025-03-26")), "2025-03-26");
        assert_eq!(version(Some("2099-01-01")), VERSIONS[0]);
        assert_eq!(version(None), VERSIONS[0]);
    }
}
