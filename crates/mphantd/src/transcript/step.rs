//! What a tool call is, for a list of steps ([`Step`]), and what it was
//! given and said, for the one a person opens.
//!
//! The harnesses name their tools and arguments differently but mean the
//! same few things, so one reading serves them all.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mphant_protocol::{MAX_STEP_BYTES, Step, StepKind};
use serde_json::{Map, Value};

use super::MAX_TITLE;
use super::patch::{self, FilePatch};

/// A tool call as a transcript has it, before the hub knows what the
/// session's working folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call {
    /// Without a target where `paths` name it.
    step: Step,
    paths: Vec<String>,
    /// When it was made, in milliseconds since the Unix epoch.
    pub began: Option<i64>,
}

impl Call {
    pub(super) fn new(tool: &str, input: &Value, began: Option<i64>) -> Self {
        let (kind, given) = read(tool, input);
        let (mut paths, mut target, mut lines) = (Vec::new(), None, None);
        match &given {
            Given::Command(command) => target = line(command),
            Given::Change(files) => {
                paths = patch::paths(files);
                lines = patch::count(files);
            }
            Given::Other => {
                if matches!(kind, StepKind::Read | StepKind::Edit) {
                    paths = path(input).map(str::to_owned).into_iter().collect();
                    if paths.is_empty()
                        && let Some(text) = patch_text(input)
                    {
                        paths = patch::named(text);
                    }
                }
                if paths.is_empty() {
                    target = subject(kind, input).as_deref().and_then(line);
                }
                if kind == StepKind::Search && target.is_none() {
                    paths = path(input).map(str::to_owned).into_iter().collect();
                }
            }
        }
        let web = |path: &String| path.starts_with("http://") || path.starts_with("https://");
        Self {
            step: Step {
                kind: if kind == StepKind::Read && paths.iter().any(web) {
                    StepKind::Web
                } else {
                    kind
                },
                title: purpose(kind, input).unwrap_or_else(|| {
                    let tool = if tool.is_empty() { "tool" } else { tool };
                    tool.to_owned()
                }),
                target,
                added: lines.map(|(added, _)| added),
                removed: lines.map(|(_, removed)| removed),
                took_ms: None,
                subagents: Vec::new(),
            },
            paths,
            began,
        }
    }

    /// The harness shortened its context, for the reason `target`.
    pub(super) fn compaction(title: &str, target: Option<&str>) -> Self {
        Self {
            step: Step {
                kind: StepKind::Compact,
                title: title.to_owned(),
                target: target.and_then(line),
                ..Step::default()
            },
            paths: Vec::new(),
            began: None,
        }
    }

    /// The step as devices see it, its paths relative to `cwd`.
    pub(super) fn shown(self, cwd: Option<&str>) -> Step {
        let mut step = self.step;
        if !self.paths.is_empty() {
            let paths: Vec<&str> = self.paths.iter().map(|path| relative(path, cwd)).collect();
            step.target = line(&paths.join(", "));
        }
        step
    }

    /// Of a call that started the subagents `ids`.
    pub(super) fn starting(mut self, ids: Vec<String>) -> Self {
        self.step.subagents = ids;
        self
    }

    /// Of a call whose transcript already says how it ended.
    pub(super) fn ended(
        mut self,
        failed: bool,
        took_ms: Option<u64>,
        lines: Option<Lines>,
    ) -> Self {
        end(&mut self.step, failed, took_ms, lines);
        self
    }
}

/// Lines added and removed.
pub(super) type Lines = (u32, u32);

/// Adds what the end of a step says of it. One that failed changed nothing.
pub(super) fn end(step: &mut Step, failed: bool, took_ms: Option<u64>, lines: Option<Lines>) {
    step.took_ms = took_ms.or(step.took_ms);
    if failed {
        (step.added, step.removed) = (None, None);
    } else if let Some((added, removed)) = lines {
        (step.added, step.removed) = (Some(added), Some(removed));
    }
}

/// `path` as it is called in the folder `cwd`.
pub(super) fn relative<'a>(path: &'a str, cwd: Option<&str>) -> &'a str {
    // macOS has `/tmp` and `/var` under `/private` too.
    fn plain(path: &str) -> &str {
        path.strip_prefix("/private")
            .filter(|rest| rest.starts_with("/tmp/") || rest.starts_with("/var/"))
            .unwrap_or(path)
    }
    let inside = cwd
        .map(|cwd| plain(cwd).trim_end_matches('/'))
        .filter(|cwd| !cwd.is_empty())
        .and_then(|cwd| plain(path).strip_prefix(cwd));
    match inside {
        Some("" | "/") => ".",
        Some(rest) if rest.starts_with('/') => &rest[1..],
        _ => path
            .strip_prefix("./")
            .filter(|rest| !rest.is_empty())
            .unwrap_or(path),
    }
}

/// What a step was given and what came of it: see
/// [`mphant_protocol::ServerMessage::StepDetail`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Detail {
    pub input: String,
    pub output: Option<String>,
    pub cut: bool,
}

/// What a call does once the user allows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    Command(String),
    Change {
        files: Vec<String>,
        /// The lines that are changed, with those around them as far as the
        /// call has them, before and after.
        old: String,
        new: String,
        /// The same as a device shows it.
        patch: String,
    },
    /// Anything else: its arguments as a person reads them.
    Other(String),
}

impl Act {
    /// All of it as a device is sent it, and whether it was too long for that.
    pub fn told(&self) -> (String, bool) {
        let (Self::Command(text) | Self::Change { patch: text, .. } | Self::Other(text)) = self;
        let text = visible(text);
        let cut = text.len() > MAX_STEP_BYTES;
        (head(text), cut)
    }

    fn change(files: &[FilePatch], cwd: Option<&str>) -> Self {
        let lines = files.iter().flat_map(|file| &file.hunks);
        let lines = lines.flat_map(|hunk| &hunk.lines);
        let (mut old, mut new) = (String::new(), String::new());
        for line in lines {
            let (sign, text) = line.split_at_checked(1).unwrap_or((" ", line));
            for (side, other) in [(&mut old, "+"), (&mut new, "-")] {
                if sign != other {
                    side.push_str(text);
                    side.push('\n');
                }
            }
        }
        let sides = files.iter().flat_map(|file| [&file.from, &file.to]);
        Self::Change {
            files: sides.flatten().cloned().collect(),
            old,
            new,
            patch: patch::render(files, cwd),
        }
    }
}

/// A call and its result as the transcript has them.
#[derive(Default)]
pub(super) struct Record {
    pub tool: String,
    pub input: Value,
    /// None until there is a result.
    pub said: Option<String>,
    /// What the harness noted that an edit changed.
    pub changed: Vec<FilePatch>,
}

impl Record {
    /// What the call does, more than one thing if it is a script; none for one
    /// whose words cannot be read.
    pub(super) fn acts(&self, cwd: Option<&str>) -> Vec<Option<Act>> {
        if self.tool.is_empty() {
            return vec![None];
        }
        let (kind, given) = read(&self.tool, &self.input);
        if let Value::String(code) = &self.input
            && code.contains("tools.")
        {
            return scripted(code, cwd);
        }
        let text = || readable(&self.input);
        vec![Some(match (given, kind) {
            (Given::Command(command), _) => Act::Command(command),
            (Given::Change(files), _) => Act::change(&files, cwd),
            // In a format of its harness's own.
            (Given::Other, StepKind::Edit) => {
                let named = || patch::named(patch_text(&self.input).unwrap_or_default());
                let file = path(&self.input).map(|path| vec![path.to_owned()]);
                Act::Change {
                    files: file.unwrap_or_else(named),
                    old: text(),
                    new: text(),
                    patch: text(),
                }
            }
            (Given::Other, _) => Act::Other(text()),
        })]
    }

    pub(super) fn detail(self, cwd: Option<&str>) -> Detail {
        let input = if self.changed.is_empty() {
            match read(&self.tool, &self.input).1 {
                Given::Command(command) => command,
                Given::Change(files) => patch::render(&files, cwd),
                Given::Other => match &self.input {
                    Value::Null => String::new(),
                    input => readable(input),
                },
            }
        } else {
            patch::render(&self.changed, cwd)
        };
        let output = self.said.map(|said| plain(&said));
        let (output, cut) = match output {
            Some(output) => {
                let (output, cut) = tail(output);
                (Some(output), cut)
            }
            None => (None, false),
        };
        Detail {
            input: head(visible(&input)),
            output,
            cut,
        }
    }
}

/// What a call asks for, where that is more than its arguments.
enum Given {
    Command(String),
    Change(Vec<FilePatch>),
    Other,
}

fn read(tool: &str, input: &Value) -> (StepKind, Given) {
    let kind = kind_of(tool);
    if let (StepKind::Run, Value::String(code)) = (kind, input) {
        return script(code);
    }
    match kind {
        StepKind::Run => match command(input) {
            // `apply_patch <<'EOF'` in a shell.
            Some(command) => match patch::envelope(&command) {
                Some(files) => (StepKind::Edit, Given::Change(files)),
                None => (kind, Given::Command(command)),
            },
            None => (kind, Given::Other),
        },
        StepKind::Edit => {
            let files = patch_text(input)
                .and_then(|text| patch::envelope(text).or_else(|| patch::unified(text)))
                .unwrap_or_else(|| patch::from_arguments(tool, input, path(input)));
            if files.is_empty() {
                (kind, Given::Other)
            } else {
                (kind, Given::Change(files))
            }
        }
        _ => (kind, Given::Other),
    }
}

/// A Codex `exec` script: JavaScript that calls the tools it needs, most
/// often one, as in `text(await tools.exec_command({cmd:"…"}))`.
fn script(code: &str) -> (StepKind, Given) {
    let mut tools = code.split("tools.").skip(1).map(|rest| {
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        &rest[..end]
    });
    let (first, more) = (tools.next(), tools.next().is_some());
    if let Some(files) = patch::envelope(code) {
        return (StepKind::Edit, Given::Change(files));
    }
    match first.map(kind_of) {
        None | Some(StepKind::Run | StepKind::Edit) => {
            let one = script_command(code).filter(|_| !more);
            let command = one.unwrap_or_else(|| code.trim().to_owned());
            (StepKind::Run, Given::Command(command))
        }
        Some(_) if more => (StepKind::Run, Given::Command(code.trim().to_owned())),
        Some(kind) => (kind, Given::Other),
    }
}

/// What the tools do that a Codex `exec` script calls, those that may ask.
fn scripted(code: &str, cwd: Option<&str>) -> Vec<Option<Act>> {
    const CALLS: &str = "tools.";
    let calls = code.match_indices(CALLS).filter_map(|(at, _)| {
        let (name, given) = code[at + CALLS.len()..].split_once('(')?;
        match kind_of(name) {
            // It goes on with a command that was allowed.
            _ if name == "write_stdin" => None,
            StepKind::Run => Some(patch::property(given, "cmd").map(Act::Command)),
            StepKind::Edit => {
                let files =
                    patch::literal(given.trim_start()).and_then(|text| patch::envelope(&text));
                Some(files.map(|files| Act::change(&files, cwd)))
            }
            _ => None,
        }
    });
    calls.collect()
}

/// What the harnesses call their tools, without case and punctuation.
fn kind_of(tool: &str) -> StepKind {
    // Another program's tool, whatever it is called.
    if tool.starts_with("mcp_") {
        return StepKind::Tool;
    }
    let name: String = tool
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match name.as_str() {
        "bash" | "shell" | "exec" | "execcommand" | "localshell" | "localshellcall"
        | "powershell" | "codemode" | "runcommand" | "runterminalcmd" | "terminal" | "eval"
        | "python" | "writestdin" | "bashoutput" | "killshell" | "killbash" | "taskoutput"
        | "taskstop" | "monitor" | "awaitshell" | "managetask" => StepKind::Run,
        "read" | "readfile" | "readmanyfiles" | "view" | "viewimage" | "ls" | "list"
        | "listdir" | "listdirectory" | "listfiles" | "notebookread" => StepKind::Read,
        "edit"
        | "multiedit"
        | "write"
        | "writefile"
        | "editfile"
        | "createfile"
        | "deletefile"
        | "delete"
        | "applypatch"
        | "patch"
        | "strreplace"
        | "strreplaceeditor"
        | "strreplacebasededittool"
        | "searchreplace"
        | "replace"
        | "notebookedit"
        | "editnotebook"
        | "astedit" => StepKind::Edit,
        "grep" | "glob" | "search" | "find" | "searchfiles" | "searchfilecontent" | "grepfiles"
        | "codebasesearch" | "codesearch" | "semanticsearch" | "semsearch" | "filesearch"
        | "astgrep" | "ripgrep" | "toolsearch" => StepKind::Search,
        "webfetch" | "websearch" | "webrun" | "fetch" | "browser" | "openurl"
        | "googlewebsearch" | "searchweb" => StepKind::Web,
        "task" | "agent" | "subagent" | "spawnagent" | "sendinput" | "sendmessage"
        | "waitagent" | "resumeagent" | "closeagent" | "hub" | "invokesubagent"
        | "definesubagent" | "managesubagents" => StepKind::Agent,
        "todo" | "todowrite" | "todoread" | "updateplan" | "createplan" | "enterplanmode"
        | "exitplanmode" | "planenter" | "planexit" | "taskcreate" | "taskupdate" | "tasklist"
        | "taskget" | "updatetodos" | "readtodos" | "updatesteps" => StepKind::Plan,
        "ask" | "askquestion" | "askuserquestion" | "askuser" | "question" | "requestuserinput" => {
            StepKind::Ask
        }
        _ => StepKind::Tool,
    }
}

/// The first of the arguments `names` that is there, with something in it.
pub(super) fn text<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .filter_map(|name| input[*name].as_str())
        .find(|text| !text.trim().is_empty())
}

fn path(input: &Value) -> Option<&str> {
    text(
        input,
        &[
            "file_path",
            "filePath",
            "path",
            "notebook_path",
            "target_file",
            "target_notebook",
            "dir_path",
            "directory",
        ],
    )
}

/// An edit given as one text, in whatever format its harness has.
fn patch_text(input: &Value) -> Option<&str> {
    let names = ["patchText", "patch_text", "patch", "input", "diff"];
    input.as_str().or_else(|| text(input, &names))
}

fn command(input: &Value) -> Option<String> {
    ["command", "cmd", "code", "script"]
        .iter()
        .find_map(|name| match &input[*name] {
            Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
            Value::Array(words) => {
                let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
                match words.as_slice() {
                    [] => None,
                    // `bash -lc …`, as Codex starts everything.
                    [_, flag, command] if matches!(*flag, "-c" | "-lc") => {
                        Some((*command).to_owned())
                    }
                    words => Some(words.join(" ")),
                }
            }
            _ => None,
        })
}

/// What the agent itself says a call is for, where its harness asks it to: omp
/// with each one (`i`), Claude Code, Grok Build and opencode (`description`)
/// and Antigravity (`toolSummary`) with a command, omp with code it runs
/// (`title`).
fn purpose(kind: StepKind, input: &Value) -> Option<String> {
    let names: &[&str] = match kind {
        StepKind::Run => &["i", "description", "toolSummary", "title"],
        _ => &["i"],
    };
    line(text(input, names)?)
}

/// What a call that is neither a command nor an edit is about.
fn subject(kind: StepKind, input: &Value) -> Option<String> {
    let names: &[&str] = match kind {
        StepKind::Search => &["pattern", "query", "regex", "glob_pattern", "glob", "pat"],
        StepKind::Web => &["url", "query", "search_term", "prompt", "q"],
        StepKind::Agent => &[
            "description",
            "title",
            "name",
            "message",
            "prompt",
            "task",
            "assignment",
        ],
        StepKind::Ask => {
            let first = &input["questions"][0];
            let names = ["question", "prompt", "header"];
            return text(first, &names)
                .or_else(|| text(input, &names))
                .map(str::to_owned)
                .or_else(|| legend(input["html"].as_str()?));
        }
        StepKind::Plan => {
            let items = ["todos", "plan", "items", "steps"]
                .iter()
                .find_map(|name| input[*name].as_array());
            return items
                .and_then(|items| {
                    let now = |item: &&Value| item["status"] == "in_progress";
                    text(items.iter().find(now)?, &["content", "step", "title"])
                })
                .or_else(|| text(input, &["subject", "title", "name"]))
                .map(str::to_owned);
        }
        // Nothing but a script's number or a list of its own.
        StepKind::Run => return None,
        _ => return argument(input),
    };
    text(input, names).map(str::to_owned)
}

/// The question of omp's form, `<legend>Create it?</legend>`.
fn legend(html: &str) -> Option<String> {
    let start = html.find("<legend")?;
    let start = start + html[start..].find('>')? + 1;
    let end = start + html[start..].find("</legend>")?;
    let mut said = String::new();
    let mut tag = false;
    for c in html[start..end].chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => said.push(c),
            _ => {}
        }
    }
    for (name, sign) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ] {
        said = said.replace(name, sign);
    }
    Some(said)
}

/// The command a Codex `exec` script runs: `tools.exec_command({cmd:"…"})`.
fn script_command(code: &str) -> Option<String> {
    let rest = &code[code.find("cmd:")? + "cmd:".len()..];
    patch::literal(rest.trim_start())
}

/// Arguments that say best what a tool step is about, in this order.
const SUBJECTS: &[&str] = &[
    "command",
    "cmd",
    "file_path",
    "filePath",
    "path",
    "pattern",
    "query",
    "url",
    "question",
    "description",
];

fn argument(input: &Value) -> Option<String> {
    SUBJECTS.iter().find_map(|name| match input.get(*name)? {
        Value::String(text) => Some(text.clone()),
        Value::Array(words) => Some(
            words
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    })
}

/// The first line of `text` that says something, cut when long.
pub(super) fn line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(shorten(&visible(line), MAX_TITLE))
}

pub(super) fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// `tool: what it works on` in one line, e.g. `Read: notes.txt` or
/// `exec: ls`: a step's [`mphant_protocol::ChatMessage::text`].
pub(super) fn title(tool: &str, input: &Value) -> String {
    let detail = match input {
        Value::String(code) => script_command(code).unwrap_or_else(|| code.clone()),
        input => argument(input).unwrap_or_default(),
    };
    let detail = detail
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let tool = if tool.is_empty() { "tool" } else { tool };
    if detail.is_empty() {
        shorten(tool, MAX_TITLE)
    } else {
        shorten(&format!("{tool}: {detail}"), MAX_TITLE)
    }
}

/// Arguments as a person reads them: a line each, `name: value`, and only
/// the value when there is one.
fn readable(input: &Value) -> String {
    let mut out = String::new();
    match input {
        Value::Object(fields) => {
            let mut given = fields.values().filter(|value| !nothing(value));
            match (given.next(), given.next()) {
                (Some(only), None) if !only.is_array() && !only.is_object() => {
                    write_value(only, 0, &mut out);
                }
                _ => write_fields(fields, 0, &mut out),
            }
        }
        input => write_value(input, 0, &mut out),
    }
    out.truncate(out.trim_end().len());
    out
}

fn nothing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

fn write_fields(fields: &Map<String, Value>, depth: usize, out: &mut String) {
    for (name, value) in fields.iter().filter(|(_, value)| !nothing(value)) {
        out.push_str(&"  ".repeat(depth));
        out.push_str(name);
        out.push(':');
        let lines = value.as_str().is_some_and(|text| text.contains('\n'));
        if lines || value.is_array() || value.is_object() {
            out.push('\n');
            write_value(value, depth + 1, out);
        } else {
            out.push(' ');
            write_value(value, 0, out);
        }
    }
}

/// Writes a value as whole lines, `depth` steps in.
fn write_value(value: &Value, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    match value {
        Value::Object(fields) => write_fields(fields, depth, out),
        Value::Array(items) => {
            for item in items {
                let at = out.len();
                write_value(item, depth + 1, out);
                // The mark takes the place of the first line's last step in.
                if out.len() > at {
                    out.replace_range(at + indent.len()..at + indent.len() + 2, "- ");
                }
            }
        }
        value => {
            let owned;
            let text = match value.as_str() {
                Some(text) => text,
                None => {
                    owned = value.to_string();
                    &owned
                }
            };
            let mut any = false;
            for line in text.lines() {
                any = true;
                out.push_str(&indent);
                out.push_str(line);
                out.push('\n');
            }
            if !any {
                out.push_str(&indent);
                out.push('\n');
            }
        }
    }
}

/// What a tool said: its text, and a line for each picture.
pub(super) fn said(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            let parts: Vec<String> = parts
                .iter()
                .filter_map(|part| match part["text"].as_str() {
                    Some(text) => Some(text.to_owned()),
                    None => picture(part),
                })
                .collect();
            parts.join("\n")
        }
        Value::Null => String::new(),
        other => readable(other),
    }
}

/// A picture as its type and size, `[image/png, 34 KB]`, in the ways the
/// harnesses keep one.
pub(super) fn picture(part: &Value) -> Option<String> {
    let source = if part["source"].is_object() {
        &part["source"]
    } else {
        part
    };
    let names = ["data", "image_url", "url", "image"];
    let data = text(source, &names)?;
    let (kind, data) = match data.strip_prefix("data:") {
        Some(rest) => rest.split_once(";base64,")?,
        None => {
            let kinds = ["media_type", "mimeType", "mediaType", "mime"];
            let kind = text(source, &kinds).unwrap_or("image");
            if data.contains("://") {
                return Some(format!("[{kind}, {data}]"));
            }
            (kind, data)
        }
    };
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    let size = match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    };
    let pixels = pixels(data).map_or_else(String::new, |(w, h)| format!(", {w}×{h}"));
    Some(format!("[{kind}{pixels}, {size}]"))
}

/// A PNG's width and height, from its first bytes in base64.
fn pixels(data: &str) -> Option<(u32, u32)> {
    let head = STANDARD.decode(data.get(..32)?).ok()?;
    let number = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        .then(|| Some((number(16)?, number(20)?)))?
}

/// Text as a terminal leaves it: without escape sequences and control
/// characters, and of a line written over with returns what was last there.
pub(super) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let sequence = match c {
            '\u{1b}' => chars.next(),
            '\u{9b}' => Some('['),
            '\u{9d}' => Some(']'),
            '\n' => {
                out.push('\n');
                start = out.len();
                continue;
            }
            '\r' => {
                if chars
                    .peek()
                    .is_some_and(|next| !matches!(next, '\n' | '\r'))
                {
                    out.truncate(start);
                }
                continue;
            }
            '\t' => {
                out.push('\t');
                continue;
            }
            c => {
                if !c.is_control() {
                    out.push(c);
                }
                continue;
            }
        };
        match sequence {
            // Up to its final byte.
            Some('[') => {
                while chars.next_if(|c| matches!(c, ' '..='?')).is_some() {}
                chars.next_if(|c| matches!(c, '@'..='~'));
            }
            // A string, up to BEL or ST; one that never ends takes no more
            // than its line.
            Some(']' | 'P' | '_' | '^' | 'X') => {
                while let Some(c) = chars.next_if(|c| *c != '\n') {
                    if matches!(c, '\u{7}' | '\u{9c}') {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            Some(' '..='/') => {
                while chars.next_if(|c| matches!(c, ' '..='/')).is_some() {}
                chars.next();
            }
            _ => {}
        }
    }
    out
}

/// Text with its control characters to be seen, as what an agent was given
/// must not hide anything.
fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' | '\t' => c,
            '\0'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('�'),
            c if c.is_control() => '�',
            c => c,
        })
        .collect()
}

/// The end of `text` that is sent, from the start of a line where it can,
/// and whether there was more.
fn tail(mut text: String) -> (String, bool) {
    if text.len() <= MAX_STEP_BYTES {
        return (text, false);
    }
    let mut from = text.len() - MAX_STEP_BYTES;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    if let Some(end) = text[from..].find('\n')
        && from + end + 1 < text.len()
    {
        from += end + 1;
    }
    text.drain(..from);
    (text, true)
}

/// The start of `text` that is sent, with a line `…` when there was more.
fn head(mut text: String) -> String {
    const MORE: &str = "\n…";
    if text.len() > MAX_STEP_BYTES {
        let mut to = MAX_STEP_BYTES - MORE.len();
        while !text.is_char_boundary(to) {
            to -= 1;
        }
        text.truncate(to);
        text.push_str(MORE);
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn shown(tool: &str, input: Value) -> (StepKind, Option<String>, Option<Lines>) {
        let step = Call::new(tool, &input, None).shown(Some("/work/proj"));
        (step.kind, step.target, step.added.zip(step.removed))
    }

    fn detail(tool: &str, input: Value, said: Option<&str>) -> Detail {
        Record {
            tool: tool.into(),
            input,
            said: said.map(str::to_owned),
            changed: Vec::new(),
        }
        .detail(Some("/work/proj"))
    }

    #[test]
    fn titles_name_the_tool_and_what_it_works_on() {
        assert_eq!(
            title(
                "Bash",
                &json!({ "command": "ls -la\nrm x", "description": "list" })
            ),
            "Bash: ls -la"
        );
        assert_eq!(
            title("shell", &json!({ "command": ["bash", "-lc", "make"] })),
            "shell: bash -lc make"
        );
        assert_eq!(
            title(
                "exec",
                &Value::String("text(await tools.exec_command({cmd:\"echo \\\"hi\\\"\"}))".into())
            ),
            "exec: echo \"hi\""
        );
        assert_eq!(title("todo", &json!({ "items": [] })), "todo");
        assert_eq!(
            title("Read", &json!({ "file_path": "x".repeat(400) }))
                .chars()
                .count(),
            MAX_TITLE + 1
        );
    }

    #[test]
    fn a_step_is_called_what_the_agent_says_it_is_for() {
        for (tool, input, wanted) in [
            (
                "Bash",
                json!({ "command": "make", "description": "Build it" }),
                "Build it",
            ),
            ("Bash", json!({ "command": "make" }), "Bash"),
            (
                "bash",
                json!({ "command": "make", "i": "Building it" }),
                "Building it",
            ),
            (
                "read",
                json!({ "path": "a", "i": "Reading a\nand b" }),
                "Reading a",
            ),
            (
                "eval",
                json!({ "code": "1 + 1", "title": "Adding" }),
                "Adding",
            ),
            (
                "run_command",
                json!({ "CommandLine": "ls", "toolSummary": "Listing files" }),
                "Listing files",
            ),
            // Its description is what it is about already.
            (
                "Task",
                json!({ "description": "Find the bug", "prompt": "Look." }),
                "Task",
            ),
            ("", json!({}), "tool"),
        ] {
            assert_eq!(Call::new(tool, &input, None).shown(None).title, wanted);
        }
    }

    #[test]
    fn a_step_says_what_kind_it_is_and_what_it_is_about() {
        use StepKind::*;
        let of = |kind, target: &str| (kind, Some(target.to_owned()), None);
        for (tool, input, wanted) in [
            (
                "Bash",
                json!({ "command": "\n make all\nls", "description": "Build" }),
                of(Run, "make all"),
            ),
            (
                "shell",
                json!({ "command": ["bash", "-lc", "make"] }),
                of(Run, "make"),
            ),
            (
                "Read",
                json!({ "file_path": "/work/proj/src/a.rs", "limit": 3 }),
                of(Read, "src/a.rs"),
            ),
            (
                "read",
                json!({ "filePath": "/work/project/a.rs" }),
                of(Read, "/work/project/a.rs"),
            ),
            ("LS", json!({ "path": "/work/proj" }), of(Read, ".")),
            (
                "read",
                json!({ "path": "https://example.com/a" }),
                of(Web, "https://example.com/a"),
            ),
            (
                "Grep",
                json!({ "pattern": "fn main", "path": "/work/proj/src" }),
                of(Search, "fn main"),
            ),
            ("WebSearch", json!({ "query": "rust" }), of(Web, "rust")),
            (
                "Task",
                json!({ "description": "Find the bug", "prompt": "Look." }),
                of(Agent, "Find the bug"),
            ),
            (
                "TodoWrite",
                json!({ "todos": [
                    { "content": "Read", "status": "completed" },
                    { "content": "Write", "status": "in_progress" },
                ] }),
                of(Plan, "Write"),
            ),
            (
                "AskUserQuestion",
                json!({ "questions": [{ "question": "Which one?", "header": "Database" }] }),
                of(Ask, "Which one?"),
            ),
            (
                "ask",
                json!({ "html": "<form><fieldset><legend>Is <b>a</b> &lt; b?</legend></fieldset></form>" }),
                of(Ask, "Is a < b?"),
            ),
            (
                "mcp__files__read",
                json!({ "path": "/work/proj/a" }),
                of(Tool, "/work/proj/a"),
            ),
            (
                "edit",
                json!({ "input": "[src/a.rs#1A2B]\nCUT 3" }),
                of(Edit, "src/a.rs"),
            ),
        ] {
            assert_eq!(shown(tool, input), wanted, "{tool}");
        }
        assert_eq!(shown("", json!({})), (Tool, None, None));
        // What would write over the list is shown, not done.
        assert_eq!(
            shown("Bash", json!({ "command": "printf '\u{1b}[2J'" })),
            of(Run, "printf '␛[2J'")
        );
    }

    #[test]
    fn a_codex_script_is_read_for_the_one_tool_it_calls() {
        let exec = |code: &str| shown("exec", Value::String(code.into()));
        assert_eq!(
            exec("text(await tools.exec_command({cmd:'make \\'all\\''}))"),
            (StepKind::Run, Some("make 'all'".into()), None)
        );
        assert_eq!(
            exec(
                "await tools.apply_patch(\"*** Begin Patch\\n*** Update File: src/a.rs\\n@@\\n-one\\n+two\\n+three\\n*** End Patch\")"
            ),
            (StepKind::Edit, Some("src/a.rs".into()), Some((2, 1)))
        );
        assert_eq!(
            exec("await tools.update_plan({plan:[]})"),
            (StepKind::Plan, None, None)
        );
        let two =
            "const a = tools.exec_command({cmd:\"ls\"});\nawait tools.exec_command({cmd:\"pwd\"});";
        assert_eq!(exec(two).0, StepKind::Run);
        assert_eq!(detail("exec", Value::String(two.into()), None).input, two);
        let heredoc =
            "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: b.txt\n+x\n*** End Patch\nEOF";
        assert_eq!(
            shown("shell", json!({ "command": ["bash", "-lc", heredoc] })),
            (StepKind::Edit, Some("b.txt".into()), Some((1, 0)))
        );
    }

    #[test]
    fn arguments_read_as_a_person_writes_them() {
        let input = json!({
            "pattern": "fn main",
            "paths": ["src", "tests"],
            "none": null,
            "options": { "case": true, "kinds": [{ "name": "a", "at": 1 }] },
            "text": "one\ntwo",
        });
        assert_eq!(
            detail("grep", input, None),
            Detail {
                input: "options:\n  case: true\n  kinds:\n    - at: 1\n      name: a\npaths:\n  - src\n  - tests\npattern: fn main\ntext:\n  one\n  two".into(),
                output: None,
                cut: false,
            }
        );
        assert_eq!(
            detail("WebSearch", json!({ "query": "rust" }), None).input,
            "rust"
        );
    }

    #[test]
    fn output_is_plain_text_and_the_end_of_it() {
        let raw = "\u{1b}[1;32mok\u{1b}[0m \u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{7}\r\n10%\r50%\r100%\n\u{1b}(Btab\there\u{8}\u{9b}31m!";
        assert_eq!(plain(raw), "ok link\n100%\ntab\there!");

        let long: String = (0..20_000).map(|n| format!("行 {n}\n")).collect();
        let read = detail("Bash", json!({ "command": "seq" }), Some(&long));
        let output = read.output.unwrap();
        assert!(read.cut && output.len() <= MAX_STEP_BYTES);
        assert!(output.starts_with("行 ") && output.ends_with("行 19999\n"));
        // One line without an end is cut inside.
        let read = detail(
            "Bash",
            json!({ "command": "x" }),
            Some(&"字".repeat(MAX_STEP_BYTES)),
        );
        assert!(read.cut && read.output.unwrap().len() > MAX_STEP_BYTES - 4);

        let read = detail(
            "Bash",
            json!({ "command": "字".repeat(MAX_STEP_BYTES) }),
            Some("ok"),
        );
        assert!(read.input.len() <= MAX_STEP_BYTES && read.input.ends_with("字\n…"));
        assert!(!read.cut);
    }

    #[test]
    fn pictures_are_named_by_type_and_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x02\x80\0\0\x01\xe0".to_vec();
        png.resize(3000, 7);
        let data = STANDARD.encode(&png);
        let read = said(&json!([
            { "type": "text", "text": "Here:" },
            { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": data } },
            { "type": "input_image", "image_url": format!("data:image/png;base64,{data}") },
            { "type": "image", "mimeType": "image/jpeg", "data": "AAAA" },
        ]));
        assert_eq!(
            read,
            "Here:\n[image/png, 640×480, 3 KB]\n[image/png, 640×480, 3 KB]\n[image/jpeg, 3 bytes]"
        );
    }
}
