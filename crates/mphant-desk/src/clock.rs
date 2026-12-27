//! The time the desk goes by. In tests it goes on only as they let it
//! [`pass`](Instant::pass), so that none of them depends on how fast it runs.

#[cfg(not(test))]
pub(crate) use std::time::Instant;

#[cfg(test)]
pub(crate) use still::Instant;

#[cfg(test)]
mod still {
    use std::cell::Cell;
    use std::ops::{Add, Sub};
    use std::time::Duration;

    thread_local! {
        /// Every test has a thread of its own, and begins after a day.
        static NOW: Cell<Duration> = const { Cell::new(Duration::from_secs(24 * 60 * 60)) };
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) struct Instant(Duration);

    impl Instant {
        /// A moment later than whatever was before.
        pub fn now() -> Self {
            Self::pass(Duration::from_nanos(1));
            Self(NOW.get())
        }

        pub fn pass(time: Duration) {
            NOW.set(NOW.get() + time);
        }

        pub fn elapsed(&self) -> Duration {
            Self::now().saturating_duration_since(*self)
        }

        pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
            self.0.saturating_sub(earlier.0)
        }

        pub fn checked_sub(&self, time: Duration) -> Option<Self> {
            self.0.checked_sub(time).map(Self)
        }
    }

    impl Add<Duration> for Instant {
        type Output = Self;

        fn add(self, time: Duration) -> Self {
            Self(self.0 + time)
        }
    }

    impl Sub<Duration> for Instant {
        type Output = Self;

        fn sub(self, time: Duration) -> Self {
            Self(self.0 - time)
        }
    }
}
