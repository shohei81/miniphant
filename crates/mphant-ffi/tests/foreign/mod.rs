//! Calls into the library as an app makes them: from threads of its own
//! language, which know nothing of the library's runtime.

use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Waits for `work` on a thread without a runtime, and lets go of it there.
pub async fn from_the_app<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> T {
    let app = thread::spawn(move || {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut work = pin!(work);
        loop {
            match work.as_mut().poll(&mut Context::from_waker(&waker)) {
                Poll::Ready(done) => return done,
                Poll::Pending => thread::park(),
            }
        }
    });
    let done = tokio::task::spawn_blocking(|| app.join());
    done.await.unwrap().expect("the call panicked")
}
