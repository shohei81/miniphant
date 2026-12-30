//! Those that connected and did not prove yet that they may. Anybody on the device can
//! do as much, so there is room for some. When there is no more, the one that waits
//! longest goes, once it had time enough to say what it wants.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Instant, timeout_at};

const MOST: usize = 48;
/// How long each may stay in any case. A page asks for a hundred things at once.
const LEAST: Duration = Duration::from_millis(500);

#[derive(Clone, Default)]
pub(super) struct Waiting(Arc<All>);

#[derive(Default)]
struct All {
    waiting: Mutex<VecDeque<(Instant, Arc<Notify>)>>,
    /// One of them went.
    went: Notify,
}

/// One of them, until it is dropped.
pub(super) struct One {
    all: Waiting,
    goes: Arc<Notify>,
}

impl Waiting {
    fn all(&self) -> MutexGuard<'_, VecDeque<(Instant, Arc<Notify>)>> {
        self.0.waiting.lock().expect("waiting lock")
    }

    /// Comes back when there is room.
    pub(super) async fn enter(&self) -> One {
        loop {
            let went = self.0.went.notified();
            let until = {
                let mut all = self.all();
                match all.front() {
                    Some((since, _)) if all.len() >= MOST => *since + LEAST,
                    _ => {
                        let goes = Arc::new(Notify::new());
                        all.push_back((Instant::now(), goes.clone()));
                        let all = self.clone();
                        return One { all, goes };
                    }
                }
            };
            if timeout_at(until, went).await.is_err()
                && let Some((_, longest)) = self.all().pop_front()
            {
                longest.notify_one();
            }
        }
    }
}

impl One {
    /// Comes back when it has to go.
    pub(super) async fn pressed(&self) {
        self.goes.notified().await;
    }
}

impl Drop for One {
    fn drop(&mut self) {
        let mut all = self.all.all();
        all.retain(|(_, one)| !Arc::ptr_eq(one, &self.goes));
        drop(all);
        self.all.0.went.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_one_that_waits_longest_makes_room_when_it_had_its_time() {
        let waiting = Waiting::default();
        let since = Instant::now();
        let mut all = Vec::new();
        for _ in 0..MOST {
            all.push(waiting.enter().await);
        }
        assert_eq!(since.elapsed(), Duration::ZERO);
        all.push(waiting.enter().await);
        assert_eq!(since.elapsed(), LEAST);
        assert!(all[0].pressed().now_or_never().is_some());
        assert!(all[1].pressed().now_or_never().is_none());

        // Nobody has to go for one that comes when another went by itself.
        let last = all.pop();
        let next = tokio::join!(waiting.enter(), async { drop(last) }).0;
        assert!(all[2].pressed().now_or_never().is_none());
        drop((all, next));
        assert_eq!(waiting.all().len(), 0);
    }
}
