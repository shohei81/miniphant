//! The names in `~/.ssh/config`, to pick one from. Only read for that: what
//! they stand for is `ssh`'s own business.

use std::fs;
use std::path::{Path, PathBuf};

use super::is_host;

/// How deep files may include others, as `ssh` has it.
const MAX_DEPTH: usize = 16;

/// A host the user's configuration names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHost {
    /// What `ssh` is given.
    pub name: String,
    /// Its address and user, where the lines under the name say so. Only to
    /// tell it from others.
    pub address: Option<String>,
    pub user: Option<String>,
}

/// The hosts `~/.ssh/config` names, and the files it includes, in their order,
/// each once. Without patterns, and without accounts that only take `git`.
pub fn ssh_hosts() -> Vec<SshHost> {
    std::env::var_os("HOME").map_or_else(Vec::new, |home| {
        let home = PathBuf::from(home);
        ssh_hosts_in(&home.join(".ssh/config"), &home)
    })
}

/// The hosts of `config`, for a user whose home folder is `home`.
pub fn ssh_hosts_in(config: &Path, home: &Path) -> Vec<SshHost> {
    let mut hosts = Vec::new();
    read(config, home, 0, &mut hosts);
    hosts.retain(|host| host.user.as_deref() != Some("git"));
    hosts
}

fn read(file: &Path, home: &Path, depth: usize, hosts: &mut Vec<SshHost>) {
    let Ok(text) = fs::read(file) else {
        return;
    };
    // The hosts the lines are about, and whether they are about every host.
    let mut about: Vec<usize> = Vec::new();
    let mut everywhere = true;
    for line in String::from_utf8_lossy(&text).lines() {
        let mut words = words(line);
        if words.is_empty() {
            continue;
        }
        let key = words.remove(0).to_ascii_lowercase();
        match key.as_str() {
            "host" => {
                everywhere = words == ["*"];
                about.clear();
                for name in words {
                    // Of a name that comes again only the first lines count
                    // for certain.
                    if is_host(&name) && !hosts.iter().any(|host| host.name == name) {
                        about.push(hosts.len());
                        hosts.push(SshHost {
                            name,
                            address: None,
                            user: None,
                        });
                    }
                }
            }
            "match" => {
                everywhere = words.len() == 1 && words[0].eq_ignore_ascii_case("all");
                about.clear();
            }
            // Under a host it holds for that host alone.
            "include" if everywhere && depth < MAX_DEPTH => {
                for pattern in &words {
                    for file in included(pattern, home) {
                        read(&file, home, depth + 1, hosts);
                    }
                }
            }
            "hostname" | "user" => {
                let Some(value) = words.into_iter().next().filter(|v| !v.contains('%')) else {
                    continue;
                };
                for &at in &about {
                    let host = &mut hosts[at];
                    let slot = if key == "user" {
                        &mut host.user
                    } else {
                        &mut host.address
                    };
                    slot.get_or_insert_with(|| value.clone());
                }
            }
            _ => {}
        }
    }
}

/// The words of a line: the keyword, which `=` may follow, and its values,
/// quoted or not. None for a comment.
fn words(line: &str) -> Vec<String> {
    let line = line.trim();
    if line.starts_with('#') {
        return Vec::new();
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(end);
    if key.is_empty() {
        return Vec::new();
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let mut words = vec![key.to_owned()];
    let (mut word, mut quoted, mut begun) = (String::new(), false, false);
    for c in rest.chars() {
        match c {
            '"' => (quoted, begun) = (!quoted, true),
            '#' if !quoted && !begun => break,
            c if c.is_whitespace() && !quoted => {
                if begun {
                    words.push(std::mem::take(&mut word));
                    begun = false;
                }
            }
            c => {
                word.push(c);
                begun = true;
            }
        }
    }
    if begun {
        words.push(word);
    }
    words
}

/// The files a pattern of `Include` means, sorted as `ssh` reads them.
fn included(pattern: &str, home: &Path) -> Vec<PathBuf> {
    let path = match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(pattern),
    };
    let mut found = vec![PathBuf::from("/")];
    for part in path.components().skip(1) {
        let part = part.as_os_str();
        let Some(text) = part.to_str().filter(|text| text.contains(['*', '?'])) else {
            for path in &mut found {
                path.push(part);
            }
            continue;
        };
        let mut next = Vec::new();
        for dir in &found {
            let entries = fs::read_dir(dir).into_iter().flatten().flatten();
            let mut names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
            names.retain(|name| {
                let name = name.to_string_lossy();
                name.starts_with('.') == text.starts_with('.')
                    && matches(text.as_bytes(), name.as_bytes())
            });
            names.sort();
            next.extend(names.into_iter().map(|name| dir.join(name)));
        }
        found = next;
    }
    found.retain(|path| path.is_file());
    found
}

fn matches(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        ([b'*', rest @ ..], _) => (0..=name.len()).any(|at| matches(rest, &name[at..])),
        ([b'?', rest @ ..], [_, name @ ..]) => matches(rest, name),
        ([a, rest @ ..], [b, name @ ..]) if a == b => matches(rest, name),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_a_person_can_pick_are_found_in_every_file() {
        let home = std::env::temp_dir().join(format!("mphant-hosts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".ssh/conf.d")).unwrap();
        fs::create_dir_all(home.join("vm")).unwrap();
        let write = |file: &str, text: &str| fs::write(home.join(file), text).unwrap();
        write(
            ".ssh/config",
            "# mine\n\
             Include conf.d/*.conf ~/vm/config missing\n\
             Host studio s # the big one\n  HostName = studio.local\n  User \"shohei\"\n\
             host *.example !bad 10.0.0.?\n  User nobody\n\
             Host github.com\n  User git\n\
             Host -oProxyCommand=id \"a b\" $(id) build-01\n  HostName %h.example\n  Port 2222\n\
             Host studio\n  User other\n\
             Match host studio\n  User third\n  Include conf.d/hidden\n",
        );
        write(".ssh/conf.d/b.conf", "Host second\n");
        write(".ssh/conf.d/a.conf", "Host first\nHostName=10.0.0.1\n");
        write(".ssh/conf.d/hidden", "Host hidden\n");
        // One that includes itself ends.
        write("vm/config", "Host orb\nMatch all\nInclude ~/vm/config\n");

        let hosts = ssh_hosts_in(&home.join(".ssh/config"), &home);
        let names: Vec<_> = hosts.iter().map(|host| host.name.as_str()).collect();
        assert_eq!(names, ["first", "second", "orb", "studio", "s", "build-01"]);
        assert_eq!(hosts[0].address.as_deref(), Some("10.0.0.1"));
        for studio in &hosts[3..5] {
            assert_eq!(studio.address.as_deref(), Some("studio.local"));
            assert_eq!(studio.user.as_deref(), Some("shohei"));
        }
        assert_eq!((&hosts[5].address, &hosts[5].user), (&None, &None));
        assert!(ssh_hosts_in(&home.join("none"), &home).is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
