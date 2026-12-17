//! JSON as the stand-ins write it: `", "` and `": "` between items and
//! every character past ASCII escaped, the form the tests match their logs
//! in. Keys come sorted, as `serde_json` keeps them.

use serde_json::Value;

/// `value` in that form.
pub fn dumps(value: &Value) -> String {
    spaced(&value.to_string())
}

/// Compact JSON text in that form, its keys in the order they came.
pub fn spaced(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() + compact.len() / 4);
    let mut in_string = false;
    let mut escaped = false;
    for c in compact.chars() {
        if in_string {
            if escaped {
                escaped = false;
                out.push(c);
            } else if c == '\\' {
                escaped = true;
                out.push(c);
            } else if c == '"' {
                in_string = false;
                out.push(c);
            } else if c.is_ascii() && c != '\x7f' {
                out.push(c);
            } else {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            ':' => out.push_str(": "),
            ',' => out.push_str(", "),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

/// Appends `line` and a newline to the file at `path`.
pub fn append(path: impl AsRef<std::path::Path>, line: &str) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(format!("{line}\n").as_bytes()).unwrap();
}

/// What the user said, past what the hub tells a model or harness before
/// it: the text after the last `"\n)\n\n"`.
pub fn said(text: &str) -> &str {
    text.rsplit("\n)\n\n").next().unwrap_or(text)
}

/// Whether `value` is something: not null, false, zero or empty.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The ref of the element `role "name"` in a page's snapshot, as the
/// pattern `role "name"[^\n]*\[ref=(\w+)\]` finds it.
pub fn snapshot_ref(snapshot: &str, role: &str, name: &str) -> String {
    let wanted = format!("{role} \"{name}\"");
    let mut from = 0;
    while let Some(at) = snapshot[from..].find(&wanted) {
        let start = from + at + wanted.len();
        let line = snapshot[start..].split('\n').next().unwrap();
        let mut found = None;
        let mut rest = line;
        while let Some(at) = rest.find("[ref=") {
            let tail = &rest[at + 5..];
            let word: String = tail
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !word.is_empty() && tail[word.len()..].starts_with(']') {
                found = Some(word);
            }
            rest = tail;
        }
        if let Some(found) = found {
            return found;
        }
        from = start;
    }
    panic!("no {wanted} with a ref in {snapshot}");
}
