//! What the user has seen on one device, told to all of them so their
//! notifications clear (#33).
//!
//! A conversation is seen down to a message when a device reports it was on
//! screen, scrolled to its end, with the app in front ([`Command::Seen`]).
//! The mark only grows, is kept in the bot's directory so devices that
//! connect later hear it, and goes when the conversation starts over. A
//! notice is seen when a device opened it ([`Command::SeenNotice`]), or,
//! for a bot's notice, when that bot's conversation was seen after it came.
//!
//! [`Command::Seen`]: mphant_protocol::Command::Seen
//! [`Command::SeenNotice`]: mphant_protocol::Command::SeenNotice

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use mphant_protocol::ServerMessage;

use crate::devices::Device;
use crate::{Hub, bots, store};

/// Notices remembered as unseen, and as seen for devices that connect.
const KEPT_NOTICES: usize = 64;

/// The notices the hub sent, as far as it remembers them.
pub(crate) struct Notices {
    next: u64,
    /// Not seen yet, oldest first, each with the bot that sent it.
    unseen: VecDeque<(u64, Option<String>)>,
    /// Seen, oldest first.
    seen: VecDeque<u64>,
}

impl Notices {
    pub(crate) fn new() -> Self {
        // Ids from the clock keep growing across restarts, so a device never
        // takes a new notice for one it showed before.
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.as_millis() as u64);
        Self {
            next: millis.max(1),
            unseen: VecDeque::new(),
            seen: VecDeque::new(),
        }
    }

    /// The id of a notice being sent now.
    pub(crate) fn issue(&mut self, bot: Option<&str>) -> u64 {
        let id = self.next;
        self.next += 1;
        if self.unseen.len() == KEPT_NOTICES {
            self.unseen.pop_front();
        }
        self.unseen.push_back((id, bot.map(str::to_owned)));
        id
    }

    /// Takes the unseen notices `which` picks and returns their ids.
    fn see(&mut self, which: impl Fn(u64, Option<&str>) -> bool) -> Vec<u64> {
        let mut taken = Vec::new();
        self.unseen.retain(|(id, bot)| {
            let picked = which(*id, bot.as_deref());
            if picked {
                taken.push(*id);
            }
            !picked
        });
        for id in &taken {
            if self.seen.len() == KEPT_NOTICES {
                self.seen.pop_front();
            }
            self.seen.push_back(*id);
        }
        taken
    }
}

fn mark_path(dir: &Path) -> PathBuf {
    dir.join(".mphant/seen")
}

/// How far the conversation in `dir` was seen; 0 for not at all.
pub(crate) fn mark(dir: &Path) -> u64 {
    fs::read_to_string(mark_path(dir))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

/// Forgets how far the conversation in `dir` was seen, for one started over.
pub(crate) fn forget(dir: &Path) -> Result<()> {
    match fs::remove_file(mark_path(dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn refuse_bots(device: &Device) -> Result<()> {
    // What the user saw is the user's to say.
    if device.name.starts_with("bot:") {
        bail!("bots cannot say what the user has seen");
    }
    Ok(())
}

impl Hub {
    fn tell(&self, message: &ServerMessage) {
        let json = serde_json::to_string(message).expect("events serialize");
        // No receivers only means no device is connected right now.
        let _ = self.events.send(json.into());
    }

    /// The conversation with `bot` was seen on `device` down to `seq`.
    pub(crate) fn seen(&self, device: &Device, bot: &str, seq: u64) -> Result<()> {
        refuse_bots(device)?;
        let bot = bots::load(&self.config.home, bot)?;
        // Nobody has seen what was not said yet.
        let seq = seq.min(self.latest_seq(&bot)?);
        let (rose, notices) = {
            let mut notices = self.notices.lock().expect("notices lock");
            let rose = seq > mark(&bot.dir);
            if rose {
                store::create_private_dir(&bot.dir.join(".mphant"))?;
                store::write_private(&mark_path(&bot.dir), seq.to_string().as_bytes())?;
            }
            // The bot's notices so far were seen with its conversation.
            (rose, notices.see(|_, from| from == Some(bot.name.as_str())))
        };
        if rose {
            self.tell(&ServerMessage::Seen {
                bot: bot.name.clone(),
                seq,
            });
        }
        if !notices.is_empty() {
            self.tell(&ServerMessage::NoticesSeen { notices });
        }
        Ok(())
    }

    /// The notice `notice` was seen on `device`.
    pub(crate) fn seen_notice(&self, device: &Device, notice: u64) -> Result<()> {
        refuse_bots(device)?;
        let notices = self
            .notices
            .lock()
            .expect("notices lock")
            .see(|id, _| id == notice);
        // One seen before, or too long ago to remember, is nothing new.
        if !notices.is_empty() {
            self.tell(&ServerMessage::NoticesSeen { notices });
        }
        Ok(())
    }

    /// What a device that connects is told about what was seen before.
    pub(crate) fn seen_so_far(&self) -> Vec<String> {
        let mut said: Vec<String> = self
            .bots
            .lock()
            .expect("bots lock")
            .iter()
            .filter_map(|bot| {
                let seq = mark(&bot.dir);
                (seq > 0).then(|| ServerMessage::Seen {
                    bot: bot.name.clone(),
                    seq,
                })
            })
            .map(|message| serde_json::to_string(&message).expect("events serialize"))
            .collect();
        let notices: Vec<u64> = self
            .notices
            .lock()
            .expect("notices lock")
            .seen
            .iter()
            .copied()
            .collect();
        if !notices.is_empty() {
            let message = ServerMessage::NoticesSeen { notices };
            said.push(serde_json::to_string(&message).expect("events serialize"));
        }
        said
    }
}
