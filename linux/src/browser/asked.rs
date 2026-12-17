//! What the bot's browser asks before it acts: an approval about a page,
//! the element on it and the form, read for the card that shows it.

/// Whether an approval is one the bot's browser waits on.
pub fn is_browser_approval(title: &str) -> bool {
    title.starts_with("browser: ")
}

/// What a browser approval asks about, as the hub words its detail: the
/// page, the element acted on, and what the form holds.
#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    pub page: String,
    pub element: Option<String>,
    pub fields: Vec<(String, String)>,
}

pub fn asked(detail: &str) -> Option<Asked> {
    let mut lines = detail.lines();
    let page = lines.next()?.strip_prefix("Page: ")?.to_owned();
    let mut asked = Asked {
        page,
        element: None,
        fields: Vec::new(),
    };
    let mut in_form = false;
    for line in lines {
        if in_form {
            match line.strip_prefix("  ").and_then(|l| l.split_once(": ")) {
                Some((label, value)) => asked.fields.push((label.to_owned(), value.to_owned())),
                // A value that went on over several lines.
                None => match asked.fields.last_mut() {
                    Some((_, value)) => {
                        value.push('\n');
                        value.push_str(line);
                    }
                    None => return None,
                },
            }
        } else if let Some(element) = line.strip_prefix("Element: ") {
            asked.element = Some(element.to_owned());
        } else if line == "Form:" {
            in_form = true;
        } else {
            return None;
        }
    }
    Some(asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_approvals_read_as_page_element_and_form() {
        let detail = "Page: https://shop.example/quote\nElement: button \"Request a quote\"\nForm:\n  Name: Ann\n  Password: •••\n  Note: one\ntwo";
        assert_eq!(
            asked(detail),
            Some(Asked {
                page: "https://shop.example/quote".into(),
                element: Some("button \"Request a quote\"".into()),
                fields: vec![
                    ("Name".into(), "Ann".into()),
                    ("Password".into(), "•••".into()),
                    ("Note".into(), "one\ntwo".into()),
                ],
            })
        );
        assert_eq!(
            asked("Page: https://shop.example/"),
            Some(Asked {
                page: "https://shop.example/".into(),
                element: None,
                fields: Vec::new(),
            })
        );
        // Anything else is shown as the hub wrote it.
        assert_eq!(asked("{\n  \"paths\": [\"/tmp/a\"]\n}"), None);
    }
}
