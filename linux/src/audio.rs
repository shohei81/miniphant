//! A call's sound: what the microphone hears goes to the hub, what the bot
//! says is played. Both streams are in the hub's format (24 kHz, mono,
//! 16-bit little-endian), and the sound server (PulseAudio, or PipeWire
//! through pipewire-pulse) converts to and from the devices.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use libpulse_binding::def::BufferAttr;
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::Direction;
use libpulse_simple_binding::Simple;
use mphant_protocol::CALL_SAMPLE_RATE;

/// 20 ms of the hub's audio.
const PIECE_BYTES: usize = CALL_SAMPLE_RATE as usize / 50 * 2;

fn spec() -> Spec {
    Spec {
        format: Format::S16le,
        channels: 1,
        rate: CALL_SAMPLE_RATE,
    }
}

/// Opens a stream that holds about `buffered` bytes in the sound server:
/// little, so that what the bot says is heard at once and an interruption
/// silences it at once.
fn open(direction: Direction, stream: &str, buffered: u32) -> Result<Simple, String> {
    let attr = BufferAttr {
        maxlength: u32::MAX,
        tlength: buffered,
        prebuf: u32::MAX,
        minreq: u32::MAX,
        fragsize: buffered,
    };
    Simple::new(
        None,
        "Miniphant",
        direction,
        None,
        stream,
        &spec(),
        None,
        Some(&attr),
    )
    .map_err(|e| format!("The sound server refused the {stream}: {e}"))
}

/// How loud a piece of audio is, from 0 to 1.
fn level(piece: &[u8]) -> f32 {
    let samples = piece
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s) as f32 / 32768.0);
    let (sum, count) = samples.fold((0.0, 0), |(sum, n), s| (sum + s * s, n + 1));
    if count == 0 {
        0.0
    } else {
        ((sum / count as f32).sqrt() * 4.0).min(1.0)
    }
}

/// Plays what the bot says, in order. Dropping it stops the sound.
pub struct Player {
    queue: Sender<(u32, Vec<u8>)>,
    /// Counts interruptions; a piece handed over before the latest one is
    /// dropped unplayed.
    epoch: Arc<AtomicU32>,
    started: Instant,
    /// When what was handed over will have been heard, in milliseconds
    /// since `started`. A provider streams its voice about as fast as it
    /// is spoken, so the queue alone is empty most of the time it speaks.
    heard_by: AtomicU64,
}

impl Player {
    pub fn start() -> Result<Self, String> {
        let stream = open(Direction::Playback, "call", PIECE_BYTES as u32 * 8)?;
        let (queue, pieces) = mpsc::channel();
        let epoch = Arc::new(AtomicU32::new(0));
        let now = epoch.clone();
        thread::Builder::new()
            .name("call playback".into())
            .spawn(move || play(stream, pieces, now))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            queue,
            epoch,
            started: Instant::now(),
            heard_by: AtomicU64::new(0),
        })
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    pub fn play(&self, audio: Vec<u8>) {
        let lasts = audio.len() as u64 * 1000 / (u64::from(CALL_SAMPLE_RATE) * 2);
        let now = self.now();
        // After a silence it is heard from now on, else after what came before.
        self.heard_by.fetch_max(now, Ordering::Relaxed);
        self.heard_by.fetch_add(lasts, Ordering::Relaxed);
        let _ = self.queue.send((self.epoch.load(Ordering::Relaxed), audio));
    }

    /// The user spoke over the bot: what was not played yet is dropped.
    pub fn interrupt(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        self.heard_by.store(self.now(), Ordering::Relaxed);
    }

    /// Whether the bot's voice is being played now.
    pub fn playing(&self) -> bool {
        self.now() < self.heard_by.load(Ordering::Relaxed)
    }
}

fn play(stream: Simple, pieces: Receiver<(u32, Vec<u8>)>, epoch: Arc<AtomicU32>) {
    let mut flushed = 0;
    while let Ok((said, audio)) = pieces.recv() {
        let now = epoch.load(Ordering::Relaxed);
        if now != flushed {
            let _ = stream.flush();
            flushed = now;
        }
        if said == now && stream.write(&audio).is_err() {
            return;
        }
    }
    let _ = stream.drain();
}

/// Hands what the microphone hears to `send`, 20 ms at a time, until it is
/// dropped. Nothing is sent while muted.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    pub muted: Arc<AtomicBool>,
    /// The latest level, as `f32` bits.
    level: Arc<AtomicU32>,
}

impl Recorder {
    pub fn start(send: impl Fn(Vec<u8>) + Send + 'static) -> Result<Self, String> {
        let stream = open(Direction::Record, "microphone", PIECE_BYTES as u32)?;
        let stop = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let level_bits = Arc::new(AtomicU32::new(0));
        let (stopped, silent, loudness) = (stop.clone(), muted.clone(), level_bits.clone());
        thread::Builder::new()
            .name("call microphone".into())
            .spawn(move || {
                let mut piece = vec![0; PIECE_BYTES];
                while !stopped.load(Ordering::Relaxed) {
                    if stream.read(&mut piece).is_err() {
                        return;
                    }
                    if silent.load(Ordering::Relaxed) {
                        loudness.store(0, Ordering::Relaxed);
                        continue;
                    }
                    loudness.store(level(&piece).to_bits(), Ordering::Relaxed);
                    send(piece.clone());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            muted,
            level: level_bits,
        })
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_has_no_level_and_a_full_swing_has_the_most() {
        assert_eq!(level(&[0; 960]), 0.0);
        let loud: Vec<u8> = (0..480)
            .flat_map(|i| if i % 2 == 0 { i16::MAX } else { i16::MIN }.to_le_bytes())
            .collect();
        assert_eq!(level(&loud), 1.0);
    }
}
