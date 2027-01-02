//! Where the web view of a page may go. What a page is made of is not trusted: it
//! stays where the app has led it, and the app hears of everything else.

use std::collections::HashSet;

use gtk::glib::{Uri, UriFlags};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The web view goes there itself.
    Here,
    /// The app says what becomes of it.
    Asked,
    /// Nobody goes there.
    Nowhere,
}

/// Before anything of an address is asked for. WebKitGTK does not tell whether it is for
/// a frame in the page or takes the page's place, which [`lands`] then knows. Only a
/// link to the internet that was clicked is the browser's in both, so that it is not
/// loaded twice.
pub fn leaves(address: &str, is_link: bool) -> Way {
    let Some(address) = parsed(address) else {
        return Way::Nowhere;
    };
    match address.scheme().as_str() {
        "http" | "https" => {
            let is_far = !address.host().is_some_and(|host| is_loopback(&host));
            if is_far && is_link {
                Way::Asked
            } else {
                Way::Here
            }
        }
        "about" | "blob" | "data" => Way::Here,
        "mailto" if is_link => Way::Asked,
        _ => Way::Nowhere,
    }
}

/// How the web view came to an address.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Came {
    /// Back or forward in what it showed.
    pub back: bool,
    /// By a form that sends something.
    pub sends: bool,
}

/// Once there is an answer that would take the page's place. `led` is where the app has
/// led the page, `known` where it led it before (see [`origin`]).
pub fn lands(address: &str, came: Came, led: Option<&str>, known: &HashSet<String>) -> Way {
    let Some(origin) = origin(address) else {
        return leaves(address, false);
    };
    let is_known = Some(origin.as_str()) == led || came.back && known.contains(&origin);
    // What a form sent to another port cannot be sent again.
    if is_known || came.sends && is_here(address) {
        Way::Here
    } else {
        Way::Asked
    }
}

/// `http://localhost:5173` of an address there.
pub fn origin(address: &str) -> Option<String> {
    let address = parsed(address)?;
    let (scheme, host) = (address.scheme(), address.host()?);
    let usual = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let port = match address.port() {
        -1 => usual,
        port => port,
    };
    Some(format!("{scheme}://{}:{port}", host.to_ascii_lowercase()))
}

/// Whether a program on the loopback serves it.
pub fn is_here(address: &str) -> bool {
    let host = parsed(address).and_then(|address| address.host());
    host.is_some_and(|host| is_loopback(&host))
}

fn is_loopback(host: &str) -> bool {
    let known = ["localhost", "127.0.0.1", "::1"];
    known.iter().any(|known| host.eq_ignore_ascii_case(known))
}

fn parsed(address: &str) -> Option<Uri> {
    Uri::parse(address, UriFlags::PARSE_RELAXED | UriFlags::ENCODED).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LED: &str = "http://localhost:5173";

    fn lands(address: &str, came: Came) -> Way {
        let known = [LED, "http://localhost:3000"].map(String::from).into();
        super::lands(address, came, Some(LED), &known)
    }

    #[test]
    fn a_page_stays_where_it_was_led() {
        let plain = Came::default();
        assert_eq!(lands("http://localhost:5173/about?x=1#y", plain), Way::Here);
        assert_eq!(lands("blob:http://localhost:5173/7f", plain), Way::Here);
        for other in [
            "http://localhost:3000/",
            "https://localhost:5173/",
            "http://127.0.0.1:5173/",
            "https://example.com/",
            "http://localhost:5173@example.com/",
            "http://localhost.example.com:5173/",
        ] {
            assert_eq!(lands(other, plain), Way::Asked, "{other}");
        }
    }

    #[test]
    fn it_goes_back_to_where_it_was_and_nowhere_else() {
        let back = Came {
            back: true,
            ..Came::default()
        };
        assert_eq!(lands("http://localhost:3000/", back), Way::Here);
        assert_eq!(lands("http://localhost:4000/", back), Way::Asked);
    }

    #[test]
    fn a_form_is_sent_to_the_machine_alone() {
        let sends = Came {
            sends: true,
            ..Came::default()
        };
        assert_eq!(lands("http://localhost:3000/login", sends), Way::Here);
        assert_eq!(lands("https://example.com/login", sends), Way::Asked);
    }

    #[test]
    fn a_link_to_the_internet_is_not_loaded_and_one_to_another_app_leads_nowhere() {
        assert_eq!(leaves("https://example.com/map", false), Way::Here);
        assert_eq!(leaves("https://example.com/map", true), Way::Asked);
        // Of a frame, as far as one can tell.
        assert_eq!(leaves("http://localhost:6006/?path=x", true), Way::Here);
        assert_eq!(leaves("mailto:ann@example.com", true), Way::Asked);
        for other in ["mphant://pair/x", "tel:110", "file:///etc/hosts", "smb://x"] {
            for is_link in [true, false] {
                assert_eq!(leaves(other, is_link), Way::Nowhere, "{other}");
            }
        }
    }
}
