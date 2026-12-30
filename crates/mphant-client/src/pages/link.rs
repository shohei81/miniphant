//! Where a link leads, by its text alone.

/// Where a link in a message leads: [`page_link`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageLink {
    /// A page that a program serves on the session's machine, for
    /// [`PageDoor::address`](super::PageDoor::address).
    Page { address: String },
    /// An HTML file in the session's folder, relative to that, for
    /// [`PageDoor::file`](super::PageDoor::file).
    File { path: String },
}

/// Whether `link` leads to a page of the session's machine or to an HTML file in
/// its `folder`, absolute, or to neither. Also for what the user types: a port
/// alone will do, as will an address without `http://`.
pub fn page_link(link: &str, folder: Option<&str>) -> Option<PageLink> {
    let link = link.trim();
    if let Some(target) = Target::read(link) {
        let address = target.address(target.https.unwrap_or(false), target.port);
        return Some(PageLink::Page { address });
    }
    let path = file(link, folder)?;
    Some(PageLink::File { path })
}

/// An address on the loopback of a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    /// None when it did not say.
    pub https: Option<bool>,
    host: &'static str,
    pub port: u16,
    /// What follows, from the `/`, `?` or `#` on.
    rest: String,
}

impl Target {
    pub(super) fn read(link: &str) -> Option<Self> {
        let link = link.trim();
        let (scheme, address) = match link.split_once("://") {
            Some((scheme, address)) => (Some(scheme), address),
            None => (None, link),
        };
        let https = match scheme {
            None => None,
            Some(scheme) if scheme.eq_ignore_ascii_case("http") => Some(false),
            Some(scheme) if scheme.eq_ignore_ascii_case("https") => Some(true),
            Some(_) => return None,
        };
        let end = address.find(['/', '?', '#']).unwrap_or(address.len());
        let (authority, rest) = address.split_at(end);
        let (host, port) = match authority.rfind(':') {
            Some(colon) if !authority[colon..].contains(']') => {
                (&authority[..colon], Some(&authority[colon + 1..]))
            }
            // A port and nothing else.
            None if scheme.is_none() && authority.bytes().all(|b| b.is_ascii_digit()) => {
                ("", Some(authority))
            }
            _ => (authority, None),
        };
        let host = match host {
            "" if scheme.is_none() => "localhost",
            host => loopback(host)?,
        };
        let port = match (port, https) {
            (Some(port), _) => port.parse().ok().filter(|&port| port != 0)?,
            (None, Some(https)) => super::usual_port(https),
            (None, None) => return None,
        };
        Some(Self {
            https,
            host,
            port,
            rest: rest.to_owned(),
        })
    }

    /// The address to load, at `port` of this device.
    pub(super) fn address(&self, https: bool, port: u16) -> String {
        let scheme = if https { "https" } else { "http" };
        let rest = match self.rest.starts_with('/') {
            true => "",
            false => "/",
        };
        let Self {
            host, rest: more, ..
        } = self;
        format!("{scheme}://{host}:{port}{rest}{more}")
    }
}

/// How a page is to call a host that is the machine itself; none for any other.
/// Nobody can connect to "all addresses" everywhere.
pub(super) fn loopback(host: &str) -> Option<&'static str> {
    const KNOWN: [(&str, &str); 5] = [
        ("localhost", "localhost"),
        ("127.0.0.1", "127.0.0.1"),
        ("[::1]", "[::1]"),
        ("0.0.0.0", "localhost"),
        ("[::]", "localhost"),
    ];
    let known = |(name, _): &&(&str, &str)| host.eq_ignore_ascii_case(name);
    KNOWN.iter().find(known).map(|(_, called)| *called)
}

/// The port of the machine that `host:port` stands for, if it is the machine
/// itself.
pub(super) fn own_port(authority: &str, https: bool) -> Option<u16> {
    let (host, port) = match authority.rfind(':') {
        Some(colon) if !authority[colon..].contains(']') => {
            (&authority[..colon], authority[colon + 1..].parse().ok()?)
        }
        _ => (authority, super::usual_port(https)),
    };
    let own = host.to_ascii_lowercase().ends_with(".localhost") || loopback(host).is_some();
    own.then_some(port)
}

/// The path of an HTML file in `folder`, relative to that.
fn file(link: &str, folder: Option<&str>) -> Option<String> {
    let link = match link.strip_prefix("file://") {
        Some(path) => path.strip_prefix("localhost").unwrap_or(path),
        None => link,
    };
    let is_html = |path: &str| {
        let name = path.rsplit('/').next().unwrap_or(path);
        let ending = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty());
        ending.is_some_and(|(_, ending)| {
            ["html", "htm", "xhtml"]
                .iter()
                .any(|html| ending.eq_ignore_ascii_case(html))
        })
    };
    // A name may have such signs in it itself.
    let end = link.find(['?', '#']).filter(|_| !is_html(link));
    let path = &link[..end.unwrap_or(link.len())];
    if path.contains("://") || !is_html(path) {
        return None;
    }
    let path = super::http::decoded(path).unwrap_or_else(|| path.to_owned());
    let inside = match path.strip_prefix('/') {
        Some(_) => {
            let folder = folder?.trim_end_matches('/');
            path.strip_prefix(folder)?.strip_prefix('/')?
        }
        None => &path,
    };
    let mut parts = Vec::new();
    for part in inside.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_the_machine_itself_is_a_page() {
        for (link, leads) in [
            ("http://localhost:5173", "http://localhost:5173/"),
            (
                "http://localhost:5173/a?b=c#d",
                "http://localhost:5173/a?b=c#d",
            ),
            ("HTTP://LocalHost:5173?x", "http://localhost:5173/?x"),
            ("https://127.0.0.1:3000/", "https://127.0.0.1:3000/"),
            ("http://0.0.0.0:8000/docs", "http://localhost:8000/docs"),
            ("http://[::1]:4321", "http://[::1]:4321/"),
            ("http://[::]:4321/", "http://localhost:4321/"),
            ("http://localhost", "http://localhost:80/"),
            ("https://localhost/x", "https://localhost:443/x"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            (" 5173 ", "http://localhost:5173/"),
            (":5173/slides", "http://localhost:5173/slides"),
        ] {
            let address = leads.to_owned();
            assert_eq!(
                page_link(link, None),
                Some(PageLink::Page { address }),
                "{link}"
            );
        }
    }

    #[test]
    fn an_html_file_of_the_folder_is_one_too() {
        let folder = Some("/src/web app");
        for (link, path) in [
            ("slides.html", "slides.html"),
            ("./out/Index.HTM#3", "out/Index.HTM"),
            ("out/../a.html?x=1", "a.html"),
            ("/src/web app/dist/index.html", "dist/index.html"),
            ("file:///src/web%20app/a%23b.html", "a#b.html"),
            ("a#b.html", "a#b.html"),
        ] {
            let path = path.to_owned();
            assert_eq!(
                page_link(link, folder),
                Some(PageLink::File { path }),
                "{link}"
            );
        }
    }

    #[test]
    fn a_name_is_the_machines_own_or_not() {
        for (authority, https, leads) in [
            ("localhost:5173", false, Some(5173)),
            ("localhost", false, Some(80)),
            ("[::1]:3000", true, Some(3000)),
            ("127.0.0.1", true, Some(443)),
            ("shop.localhost:3000", false, Some(3000)),
            ("example.com:80", false, None),
            ("localhost.example.com:80", false, None),
            ("192.168.0.7:80", false, None),
            ("localhost:x", false, None),
        ] {
            assert_eq!(own_port(authority, https), leads, "{authority}");
        }
    }

    #[test]
    fn all_else_is_for_others() {
        for link in [
            "https://example.com/index.html",
            "http://localhost.example.com:80/",
            "http://me@localhost:80/",
            "http://192.168.0.7:5173",
            "ftp://localhost:21/a.html",
            "localhost",
            "http://localhost:0",
            "http://localhost:70000",
            "src/index.html:12",
            "src/main.rs",
            ".html",
            "../other/a.html",
            "/src/web application/a.html",
            "/src/web app/../secret.html",
            "",
        ] {
            assert_eq!(page_link(link, Some("/src/web app")), None, "{link}");
        }
        assert_eq!(page_link("/src/a.html", None), None);
    }
}
