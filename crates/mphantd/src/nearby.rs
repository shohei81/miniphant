//! Being seen by other machines on the local network, while an app on this
//! one wants it.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use mphant_client::nearby::Reach;
use mphant_protocol::ask::{SERVICE, TXT_KEY, TXT_NAME, TXT_PORT6, TXT_VERSION, shown_name};
use mphant_protocol::hex;
use tokio::sync::watch;

use crate::Hub;
use crate::peer::Announced;

/// The connections that want the hub visible, by number, with the digests of
/// their devices' secrets: names change hands.
pub(crate) struct Wanted {
    by: watch::Sender<BTreeMap<u64, String>>,
}

impl Wanted {
    pub(crate) fn new() -> Self {
        Self {
            by: watch::Sender::new(BTreeMap::new()),
        }
    }

    /// Wants the hub visible for the device with this digest, until dropped.
    pub(crate) fn hold(&self, digest: &str) -> Hold {
        let mut number = 0;
        self.by.send_modify(|by| {
            number = by.last_key_value().map_or(0, |(last, _)| last + 1);
            by.insert(number, digest.to_owned());
        });
        Hold {
            by: self.by.clone(),
            number,
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<BTreeMap<u64, String>> {
        self.by.subscribe()
    }

    /// The app that gets the way to a machine which was let in on `device`,
    /// both by the digests of their secrets: this machine's own app, which is the one that wants it
    /// visible. A phone may be where the user answers, but it is this
    /// machine they gave the other to.
    pub(crate) fn app(&self, device: &str) -> Option<String> {
        let by = self.by.borrow();
        let own = by.values().find(|&digest| digest == device);
        own.or(by.values().next()).cloned()
    }
}

/// See [`Wanted::hold`].
pub(crate) struct Hold {
    by: watch::Sender<BTreeMap<u64, String>>,
    number: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.by.send_modify(|by| {
            by.remove(&self.number);
        });
    }
}

impl Hub {
    /// Keeps the hub reachable and announced for as long as an app wants it
    /// seen, whatever ports it has.
    pub(crate) async fn be_seen(&self) {
        let mut wanted = self.wanted.subscribe();
        let mut at = self.peer.announced();
        loop {
            if wanted.wait_for(|by| !by.is_empty()).await.is_err() {
                return;
            }
            let _visible = self.peer.visible();
            let mut shown = None;
            // Held for what its end does.
            let mut _announcement = None;
            loop {
                let now = at.borrow_and_update().clone();
                if now != shown {
                    // The old one says goodbye before the new one comes.
                    _announcement = None;
                    _announcement = now.as_ref().and_then(|now| {
                        Announcement::start(self.config.nearby, &self.config.machine, now)
                            .inspect_err(|e| eprintln!("mphd: {e:#}"))
                            .ok()
                    });
                    shown = now;
                }
                tokio::select! {
                    _ = wanted.wait_for(BTreeMap::is_empty) => break,
                    changed = at.changed() => if changed.is_err() { return },
                }
            }
        }
    }
}

/// The hub on the local network. Dropped, it says goodbye there.
pub(crate) struct Announcement(ServiceDaemon);

impl Announcement {
    pub(crate) fn start(reach: Reach, machine: &str, at: &Announced) -> Result<Self> {
        let key = hex::encode(&at.id);
        let name = shown_name(machine).unwrap_or_else(|| "?".to_owned());
        let port = at.v4.or(at.v6).context("no port")?;
        let mut texts = vec![
            (TXT_KEY, key.clone()),
            (TXT_NAME, name),
            (TXT_VERSION, env!("CARGO_PKG_VERSION").to_owned()),
        ];
        if let Some(port) = at.v6 {
            texts.push((TXT_PORT6, port.to_string()));
        }
        // A host name of its own: the machine's belongs to the system's
        // mDNS responder, which would see a rival in this one.
        let instance = &key[..32];
        let host = format!("mphant-{instance}.local.");
        let start = || {
            let service = ServiceInfo::new(SERVICE, instance, &host, "", port, &texts[..])?
                .enable_addr_auto();
            let daemon = reach.daemon()?;
            daemon.register(service)?;
            Ok::<_, mdns_sd::Error>(daemon)
        };
        Ok(Self(start().context("cannot announce this machine")?))
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, UdpSocket};
    use std::sync::Arc;
    use std::time::Duration;

    use mphant_client::nearby::{Found, Nearby, NearbyListener};
    use tokio::time::timeout;

    use super::*;

    struct Seen(watch::Sender<Vec<Found>>);

    impl NearbyListener for Seen {
        fn changed(&self, machines: Vec<Found>) {
            self.0.send_replace(machines);
        }
    }

    fn at(n: u8, port: u16) -> Announced {
        Announced {
            id: [n; 32],
            v4: Some(port),
            v6: Some(port + 1),
        }
    }

    async fn names(seen: &mut watch::Receiver<Vec<Found>>, wanted: &[&str]) {
        let there =
            seen.wait_for(|machines| machines.iter().map(|m| &*m.name).eq(wanted.iter().copied()));
        timeout(Duration::from_secs(20), there)
            .await
            .unwrap_or_else(|_| panic!("not {wanted:?}"))
            .unwrap();
    }

    /// On loopback and a port of the test's own, so nobody else hears it.
    #[tokio::test]
    async fn machines_come_and_go_with_all_they_say() {
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let reach = Reach::Machine { port };
        let studio = Announcement::start(reach, "studio", &at(2, 4001)).unwrap();
        let (sender, mut seen) = watch::channel(Vec::new());
        let looking = Nearby::look_on(reach, Arc::new(Seen(sender))).unwrap();
        names(&mut seen, &["studio"]).await;
        let found = seen.borrow()[0].clone();
        assert_eq!(found.id, [2; 32]);
        assert_eq!(found.version, env!("CARGO_PKG_VERSION"));
        // The interface may have more addresses than this one.
        assert!(
            found
                .addrs
                .contains(&SocketAddr::from(([127, 0, 0, 1], 4001)))
        );

        // Two of one name are two machines.
        let _attic = Announcement::start(reach, "\u{202e}attic\n", &at(3, 4003)).unwrap();
        let other = Announcement::start(reach, "studio", &at(4, 4005)).unwrap();
        names(&mut seen, &["attic", "studio", "studio"]).await;

        drop(studio);
        names(&mut seen, &["attic", "studio"]).await;
        assert_eq!(seen.borrow()[1].id, [4; 32]);
        drop(other);
        names(&mut seen, &["attic"]).await;
        drop(looking);
        assert!(
            timeout(Duration::from_secs(20), async {
                while seen.changed().await.is_ok() {}
            })
            .await
            .is_ok()
        );
    }

    #[test]
    fn visible_while_any_connection_wants_it() {
        let wanted = Wanted::new();
        let by = wanted.subscribe();
        assert_eq!(wanted.app("phone"), None);
        let app = wanted.hold("studio");
        let other = wanted.hold("studio-2");
        // Answered on a phone, the machine's own app gets the other machine.
        assert_eq!(wanted.app("phone").unwrap(), "studio");
        assert_eq!(wanted.app("studio-2").unwrap(), "studio-2");
        drop(app);
        assert_eq!(by.borrow().len(), 1);
        assert_eq!(wanted.app("phone").unwrap(), "studio-2");
        drop(other);
        assert!(by.borrow().is_empty());
    }
}
