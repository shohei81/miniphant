//! Asking a machine on the same network to let this one in, without a code
//! to carry over.
//!
//! A hub that is visible ([`crate::Command::Visible`]) announces itself as
//! [`SERVICE`]. Whoever wants in connects to the key it announced, with
//! [`ALPN`], opens a stream, and in it a TLS 1.3 session with the hub's
//! certificate. Neither the announcement nor the certificate proves anything
//! yet: anybody on the network could have sent them, and could sit in
//! between. So both machines show six digits, and a person sees whether they
//! are the same and says so on each: the asked machine's *Allow* gives an
//! invitation, and the asking one uses it, and gives its own, only after its
//! user confirmed the digits too. Otherwise anybody could announce themselves
//! under a known name and allow whoever asks.
//!
//! ```text
//! asking                                   asked
//!   Hello { name, kind, both }  ─────────►
//!                               ◄─────────  Commitment = H(ends, its nonce)
//!   Nonce                       ─────────►
//!                               ◄─────────  Nonce
//!          both show digits = H(ends, both nonces)
//!                               ◄─────────  Allowed { link, both } | Refused | …
//!   Back { machine, link }      ─────────►  only when both ways
//!                               ◄─────────  Taken
//! ```
//!
//! This is Bluetooth's numeric comparison. The [`Ends`] are both machines'
//! keys and the TLS session itself, so somebody in between, who has a session
//! with each side, makes each side show digits of its own. The commitment
//! keeps them from steering those digits: the asked side is bound to its
//! nonce before it sees the other's, and the asking side gives its own before
//! it learns the asked one's. Whoever is in between has one try in a million
//! each time a person compares.
//!
//! Messages are JSON behind their length, a `u16` big-endian, at most
//! [`MAX_MESSAGE`].

use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{DeviceKind, Introduced};

/// What a visible hub announces with DNS-SD. The instance is the first half
/// of its peer key in hex: the whole is one character too long for a name.
pub const SERVICE: &str = "_miniphant._udp.local.";
/// The keys of its TXT record: its peer key in hex, the machine's name and
/// Miniphant's version.
pub const TXT_KEY: &str = "k";
pub const TXT_NAME: &str = "n";
pub const TXT_VERSION: &str = "v";
/// The port for IPv6, which the endpoint has a socket of its own for; the
/// service's port is the one for IPv4.
pub const TXT_PORT6: &str = "p6";

/// Names this conversation to the hub's endpoint, and its version.
pub const ALPN: &[u8] = b"mphant/ask/1";

/// The label the TLS session is exported under for [`Ends::session`].
pub const SESSION_LABEL: &[u8] = b"EXPORTER-mphant-ask-1";

/// How long the asked machine waits for its user.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// The longest message, without its length.
pub const MAX_MESSAGE: usize = 4096;

/// The most characters of a machine's name that are shown or announced. So
/// it fits a TXT string, whatever the script.
pub const MAX_NAME: usize = 60;

/// What the asking machine says.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Asking {
    Hello {
        /// What it is called; shown by the asked machine as [`shown_name`].
        name: String,
        kind: DeviceKind,
        /// It has a hub of its own that can let the other one in, too.
        both: bool,
    },
    Nonce {
        #[serde(with = "bytes")]
        nonce: [u8; 32],
    },
    /// An invitation to the asking machine, for [`Asked::Allowed`] with
    /// `both`.
    Back(Introduced),
}

/// What the asked machine says.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Asked {
    /// [`Ends::commitment`] to its nonce.
    Commitment {
        #[serde(with = "bytes")]
        commitment: [u8; 32],
    },
    Nonce {
        #[serde(with = "bytes")]
        nonce: [u8; 32],
    },
    /// An invitation, for the asking device to enrol with. With `both` it
    /// waits for [`Asking::Back`].
    Allowed { link: String, both: bool },
    /// [`Asking::Back`] arrived.
    Taken,
    /// Its user said no, now or a short while ago.
    Refused,
    /// Nobody answered.
    TimedOut,
    /// Somebody else is asking.
    Busy,
}

/// Between whom the digits are: what each side knows for itself, and what
/// differs between two sides that somebody sits between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ends {
    /// The asking side's peer key, as the asked side sees it.
    pub asking: [u8; 32],
    /// The key the asking side connected to.
    pub asked: [u8; 32],
    /// Keying material exported from the TLS session under
    /// [`SESSION_LABEL`]: the same on both sides of one session, and of no
    /// other.
    pub session: [u8; 32],
}

impl Ends {
    /// What the asked side sends before it sees the asking side's nonce.
    pub fn commitment(&self, asked_nonce: &[u8; 32]) -> [u8; 32] {
        self.hash(b"mphant ask 1 commitment\0", &[asked_nonce])
    }

    /// The digits both sides show.
    pub fn digits(&self, asking_nonce: &[u8; 32], asked_nonce: &[u8; 32]) -> String {
        let hash = self.hash(b"mphant ask 1 digits\0", &[asking_nonce, asked_nonce]);
        let (first, _) = hash.split_first_chunk().expect("a hash has 32 bytes");
        format!("{:06}", u64::from_be_bytes(*first) % 1_000_000)
    }

    /// Everything after the label has a fixed length, so no two inputs read
    /// the same.
    fn hash(&self, label: &[u8], nonces: &[&[u8; 32]]) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(label);
        for part in [&self.asking, &self.asked, &self.session] {
            hash.update(part);
        }
        for nonce in nonces {
            hash.update(nonce);
        }
        hash.finalize().into()
    }
}

/// A name another machine gave itself, as it may stand in a list or a
/// question: one line, without characters that hide or reorder others, at
/// most [`MAX_NAME`] long. `None` when nothing is left.
pub fn shown_name(name: &str) -> Option<String> {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
    };
    let mut shown = String::new();
    for word in name.split_whitespace() {
        let word = word.chars().filter(|&c| !hidden(c));
        let start = shown.len();
        shown.extend(word);
        if shown.len() > start && start > 0 {
            shown.insert(start, ' ');
        }
    }
    if let Some((end, _)) = shown.char_indices().nth(MAX_NAME) {
        shown.truncate(end);
    }
    (!shown.is_empty()).then_some(shown)
}

/// 32 bytes as lowercase hex.
mod bytes {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::hex;

    pub fn serialize<S: Serializer>(bytes: &[u8; 32], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<[u8; 32], D::Error> {
        let text = String::deserialize(from)?;
        hex::decode(&text)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| D::Error::custom("not 32 bytes in hex"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDS: Ends = Ends {
        asking: [1; 32],
        asked: [2; 32],
        session: [3; 32],
    };

    #[test]
    fn digits_are_six_and_the_same_for_the_same_ends_and_nonces() {
        for n in 0..200 {
            let digits = ENDS.digits(&[n; 32], &[7; 32]);
            assert_eq!(digits.len(), 6, "{digits}");
            assert!(digits.bytes().all(|b| b.is_ascii_digit()), "{digits}");
            assert_eq!(digits, ENDS.digits(&[n; 32], &[7; 32]));
        }
    }

    #[test]
    fn every_part_counts() {
        let digits = ENDS.digits(&[5; 32], &[7; 32]);
        for other in [
            Ends {
                asking: [9; 32],
                ..ENDS
            },
            Ends {
                asked: [9; 32],
                ..ENDS
            },
            Ends {
                session: [9; 32],
                ..ENDS
            },
            // The two ends changed places.
            Ends {
                asking: ENDS.asked,
                asked: ENDS.asking,
                ..ENDS
            },
        ] {
            assert_ne!(other.digits(&[5; 32], &[7; 32]), digits);
            assert_ne!(other.commitment(&[7; 32]), ENDS.commitment(&[7; 32]));
        }
        assert_ne!(ENDS.digits(&[7; 32], &[5; 32]), digits);
        assert_ne!(ENDS.commitment(&[5; 32]), ENDS.commitment(&[7; 32]));
    }

    #[test]
    fn a_name_is_one_line_that_hides_nothing() {
        for (given, shown) in [
            ("studio", Some("studio")),
            ("  Shohei's\n MacBook\tPro ", Some("Shohei's MacBook Pro")),
            ("書斎の iMac", Some("書斎の iMac")),
            ("oidu\u{202e}ts", Some("oiduts")),
            ("a \u{200b} b", Some("a b")),
            ("\u{1b}[31mred", Some("[31mred")),
            ("\u{200b}\u{feff} \n", None),
            ("", None),
        ] {
            assert_eq!(shown_name(given).as_deref(), shown, "{given:?}");
        }
        let long = shown_name(&"機".repeat(500)).unwrap();
        assert_eq!(long.chars().count(), MAX_NAME);
        assert!(TXT_NAME.len() + 1 + MAX_NAME * 4 <= 255);
    }

    #[test]
    fn a_nonce_of_another_length_is_no_message() {
        let nonce = serde_json::to_string(&Asking::Nonce { nonce: [10; 32] }).unwrap();
        assert!(serde_json::from_str::<Asking>(&nonce).is_ok());
        for wrong in [nonce.replacen("0a", "", 1), nonce.replacen("0a", "0A", 1)] {
            assert!(serde_json::from_str::<Asking>(&wrong).is_err(), "{wrong}");
        }
    }
}
