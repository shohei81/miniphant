//! The engines known by name: harnesses spoken to over ACP, model
//! providers with an OpenAI-compatible API, and remote agents.

use crate::bots::Trust;

pub(crate) struct Harness {
    pub(crate) name: &'static str,
    /// What people call it.
    pub(crate) title: &'static str,
    pub(crate) command: &'static [&'static str],
    /// Whether the hub can make it ask the user before it runs a command,
    /// changes or deletes a file, or reaches the network: by `modes`,
    /// `env`, or a flag in `command`.
    pub(crate) asks: bool,
    /// The ACP session modes in which it asks. The first is set on every
    /// session the hub opens, and again when the harness leaves them all.
    pub(crate) modes: &'static [&'static str],
    /// Environment it is started with.
    pub(crate) env: &'static [(&'static str, &'static str)],
    /// How it is told that the hub's own MCP tools need no asking of its
    /// own, where it asks before acting.
    pub(crate) trust: Trust,
    /// Whether it asks before some actions in a form (ACP `elicitation`)
    /// rather than a permission request, and refuses them unasked unless
    /// the hub says it takes forms. Only omp: its `write` and `edit`.
    pub(crate) forms: bool,
    /// Whether it was seen to take the hub's MCP server from `session/new`
    /// and use its tools ("Tools over MCP" in `docs/engines.md`). The
    /// others are given the server too, but told the `mph` command line.
    pub(crate) mcp: bool,
}

/// opencode's permission rules (`OPENCODE_PERMISSION`, merged over the
/// user's own `permission` config; the last matching rule wins): everything
/// asks except reading and searching inside its directory. Outside it the
/// `external_directory` rule asks too, and so do `.env` files. The tools of
/// the hub's MCP server ([`MCP_SERVER`](crate::bots::MCP_SERVER), named `<server>_<tool>`) do not:
/// the hub judges every call to them.
pub(crate) const OPENCODE_ASKS: &str = r#"{"*":"ask","read":{"*":"allow","*.env":"ask","*.env.*":"ask","*.env.example":"allow"},"glob":"allow","grep":"allow","list":"allow","lsp":"allow","todoread":"allow","todowrite":"allow","miniphant_*":"allow"}"#;

/// Claude Code's SDK options in ACP `_meta` (`claude-agent-acp` passes
/// `claudeCode.options` on to the SDK): allowed outright, the tools of the
/// hub's MCP server ([`MCP_SERVER`](crate::bots::MCP_SERVER)) are run without Claude Code asking.
pub(crate) const CLAUDE_TRUSTS: &str =
    r#"{"claudeCode":{"options":{"allowedTools":["mcp__miniphant"]}}}"#;

/// Grok Build's permission rule allowing the tools of the hub's MCP server
/// ([`MCP_SERVER`](crate::bots::MCP_SERVER)), which it names `<server>__<tool>`.
pub(crate) const GROK_TRUSTS: &str = "MCPTool(miniphant__*)";

/// Harnesses known by name, with the command that makes each speak the
/// Agent Client Protocol on its standard streams, and what makes each ask
/// before it acts (`docs/engines.md`, "Asking before acting"):
///
/// - opencode: its permission rules, `OPENCODE_ASKS`.
/// - Codex (`codex-acp`): the session mode `read-only`, Codex's sandbox
///   with no writes and no network and approvals on request from the user
///   rather than Codex's own reviewer. It starts in it too
///   (`INITIAL_AGENT_MODE`).
/// - Claude Code (`claude-agent-acp`): the session mode `default`, "always
///   ask before making changes", whatever `permissions.defaultMode` the
///   user's settings or a resumed session had; or `plan`, which changes
///   nothing and asks to leave.
/// - omp: `--approval-mode always-ask`, over its settings. Its own `write`
///   and `edit` ask in a form, the rest by permission request (`forms`).
/// - Grok Build: `--permission-mode default` ("ask"), with its Auto mode
///   turned off (`GROK_AUTO_PERMISSION_MODE`), which a user's Claude Code
///   `defaultMode: auto` would otherwise start it in. Its ACP modes (Agent,
///   Plan, Ask) are not permission modes; the hub leaves them alone.
/// - Gemini CLI, Hermes and Kimi Code are not made to ask: not checked.
///
/// Each is also told, where it needs telling, that the tools of `mph mcp`
/// need no asking of its own (`trust`; "Tools over MCP" in
/// `docs/engines.md`): the hub judges every call to them.
pub(crate) const HARNESSES: &[Harness] = &[
    Harness {
        name: "opencode",
        title: "OpenCode",
        command: &["opencode", "acp"],
        asks: true,
        modes: &[],
        env: &[("OPENCODE_PERMISSION", OPENCODE_ASKS)],
        trust: Trust::Nothing,
        forms: false,
        mcp: true,
    },
    Harness {
        name: "codex",
        title: "Codex",
        command: &["npx", "-y", "@agentclientprotocol/codex-acp"],
        asks: true,
        modes: &["read-only"],
        env: &[("INITIAL_AGENT_MODE", "read-only")],
        trust: Trust::Nothing,
        forms: false,
        mcp: true,
    },
    Harness {
        name: "claude",
        title: "Claude Code",
        command: &["npx", "-y", "@agentclientprotocol/claude-agent-acp"],
        asks: true,
        modes: &["default", "plan"],
        env: &[],
        trust: Trust::Meta(CLAUDE_TRUSTS),
        forms: false,
        mcp: true,
    },
    Harness {
        name: "gemini",
        title: "Gemini CLI",
        command: &["gemini", "--acp"],
        asks: false,
        modes: &[],
        env: &[],
        trust: Trust::Nothing,
        forms: false,
        mcp: false,
    },
    Harness {
        name: "omp",
        title: "omp",
        command: &["omp", "acp", "--approval-mode", "always-ask"],
        asks: true,
        modes: &[],
        env: &[],
        trust: Trust::ApprovalOverlay,
        forms: true,
        mcp: true,
    },
    Harness {
        name: "grok",
        title: "Grok Build",
        // Its own process, not a shared leader the flags and environment
        // would not reach; the hub's MCP tools allowed, the hub judging
        // every call to them.
        command: &[
            "grok",
            "--no-auto-update",
            "--permission-mode",
            "default",
            "--allow",
            GROK_TRUSTS,
            "agent",
            "--no-leader",
            "stdio",
        ],
        asks: true,
        modes: &[],
        env: &[("GROK_AUTO_PERMISSION_MODE", "false")],
        trust: Trust::Nothing,
        forms: false,
        mcp: true,
    },
    Harness {
        name: "hermes",
        title: "Hermes",
        command: &["hermes", "acp"],
        asks: false,
        modes: &[],
        env: &[],
        trust: Trust::Nothing,
        forms: false,
        mcp: false,
    },
    Harness {
        name: "kimi",
        title: "Kimi Code",
        command: &["kimi", "acp"],
        asks: false,
        modes: &[],
        env: &[],
        trust: Trust::Nothing,
        forms: false,
        mcp: false,
    },
];

pub(crate) struct Provider {
    pub(crate) name: &'static str,
    /// What people call it.
    pub(crate) title: &'static str,
    /// The base address of its OpenAI-compatible API.
    pub(crate) base_url: &'static str,
    pub(crate) needs_key: bool,
}

/// Model providers known by name. The key is the vault secret named like
/// the provider.
///
/// Zhipu (GLM) and Moonshot (Kimi) run one platform for mainland China and
/// one for everywhere else, with separate accounts and keys; the `-cn` names
/// are the mainland ones. DeepSeek has a single address.
///
/// Meta serves its Muse models (Muse Spark, Wonder, Ember) through the Meta
/// Model API; its terms let the key be used only by its owner, not through a
/// gateway for others (`docs/other-bots.md`).
pub(crate) const PROVIDERS: &[Provider] = &[
    Provider {
        name: "openai",
        title: "OpenAI",
        base_url: "https://api.openai.com/v1",
        needs_key: true,
    },
    Provider {
        name: "anthropic",
        title: "Anthropic",
        base_url: "https://api.anthropic.com/v1",
        needs_key: true,
    },
    Provider {
        name: "google",
        title: "Google Gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        needs_key: true,
    },
    Provider {
        name: "xai",
        title: "xAI",
        base_url: "https://api.x.ai/v1",
        needs_key: true,
    },
    Provider {
        name: "openrouter",
        title: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        needs_key: true,
    },
    Provider {
        name: "groq",
        title: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        needs_key: true,
    },
    Provider {
        name: "deepseek",
        title: "DeepSeek",
        base_url: "https://api.deepseek.com",
        needs_key: true,
    },
    Provider {
        name: "zhipu",
        title: "GLM",
        base_url: "https://api.z.ai/api/paas/v4",
        needs_key: true,
    },
    Provider {
        name: "zhipu-cn",
        title: "GLM",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        needs_key: true,
    },
    Provider {
        name: "moonshot",
        title: "Kimi",
        base_url: "https://api.moonshot.ai/v1",
        needs_key: true,
    },
    Provider {
        name: "moonshot-cn",
        title: "Kimi",
        base_url: "https://api.moonshot.cn/v1",
        needs_key: true,
    },
    Provider {
        name: "meta",
        title: "Meta",
        base_url: "https://api.meta.ai/v1",
        needs_key: true,
    },
    Provider {
        name: "ollama",
        title: "Ollama",
        base_url: "http://127.0.0.1:11434/v1",
        needs_key: false,
    },
];

/// A remote agent: the vendor runs the agent and its session, the hub sends
/// the user's messages and shows what comes back (`remote.rs`).
pub(crate) struct Remote {
    pub(crate) name: &'static str,
    /// What people call it.
    pub(crate) title: &'static str,
    /// The base address of its API.
    pub(crate) base_url: &'static str,
}

/// Remote agents known by name. The key is the vault secret named like the
/// engine.
///
/// OpenAI's Agents API is in beta (`OpenAI-Beta: agents=v1`); its key needs
/// `api.agents.read`, `api.agents.write` and `api.responses.write`, which
/// an ordinary `openai` key may not have, hence a secret of its own.
pub(crate) const REMOTES: &[Remote] = &[Remote {
    name: "openai-agents",
    title: "OpenAI Agents (beta)",
    base_url: "https://api.openai.com/v1",
}];
