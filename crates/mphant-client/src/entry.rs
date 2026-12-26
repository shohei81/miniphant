//! Which of an app's entries a login belongs to. A machine is known by its
//! hub's certificate and nothing else: what it calls itself anybody can say.

use mphant_protocol::hex;
use mphant_protocol::login::{Invitation, Login};

/// The fingerprint of the hub a stored text leads to: of a login, an
/// invitation, or a pairing link from before there was either, which leads
/// nowhere any more but names the same hub.
pub fn hub_of(link: &str) -> Option<[u8; 32]> {
    let link = link.trim();
    if let Ok(login) = link.parse::<Login>() {
        return Some(login.fingerprint);
    }
    if let Ok(invitation) = link.parse::<Invitation>() {
        return Some(invitation.fingerprint);
    }
    let (_, code) = link.strip_prefix("mphant://")?.split_once("/mph1.")?;
    let (fingerprint, _) = code.split_once('.')?;
    hex::decode(fingerprint)?.try_into().ok()
}

/// Whether `new` leads to the hub of the entry that keeps `old`, so that it
/// takes the place of `old`. Nothing else may take an entry's place: not a
/// machine of the same name, and not one an entry without a readable login
/// might have been.
pub fn same_hub(old: &str, new: &str) -> bool {
    hub_of(old).is_some_and(|hub| hub_of(new) == Some(hub))
}

/// `name`, with a number behind it while an entry in `taken` has it: a
/// machine that is not the same must not look the same.
pub fn free_name<'a>(name: &str, taken: impl IntoIterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = taken.into_iter().map(str::trim).collect();
    let is_free = |name: &str| {
        !taken
            .iter()
            .any(|t| t.to_lowercase() == name.to_lowercase())
    };
    let name = name.trim();
    if is_free(name) {
        return name.to_owned();
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|name| is_free(name))
        .expect("there are more numbers than entries")
}

#[cfg(test)]
mod tests {
    use mphant_protocol::login::Reach;

    use super::*;

    #[test]
    fn an_entry_is_found_by_its_hub_and_by_no_other() {
        let login = |byte| {
            Login {
                reach: Reach::Local("127.0.0.1:4747".parse().unwrap()),
                fingerprint: [byte; 32],
                secret: [9; 32],
            }
            .to_string()
        };
        let code = format!("mph1.{}.{}", "07".repeat(32), "0".repeat(64));
        for old in [
            login(7),
            format!("mphant://studio.example:4747/{code}"),
            format!("mphant:///{code}?relay=relay.example"),
        ] {
            assert!(same_hub(&old, &login(7)), "{old}");
            assert!(!same_hub(&old, &login(8)), "{old}");
        }
        // Two that cannot be read are not the same for that.
        assert!(!same_hub("", "") && !same_hub("mphant://x", "mphant://x"));
    }

    #[test]
    fn another_machine_of_the_same_name_can_be_told_apart() {
        assert_eq!(free_name("studio", ["build"]), "studio");
        assert_eq!(free_name("Studio ", ["studio", "Studio 2"]), "Studio 3");
    }
}
