use std::{
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use tracing::{info, warn};

/// how long shutdown waits for all its workers together
pub(crate) const STOP_LIMIT: Duration = Duration::from_secs(3);
const CHECK_INTERVAL: Duration = Duration::from_millis(2);

/// waits for workers that were already told to stop. One that is stuck in the kernel, on a
/// dead network mount for example, is left behind: nothing can interrupt it, and waiting
/// would keep the screen, the seat and every client connection
pub(crate) fn join_all(workers: impl IntoIterator<Item = Option<JoinHandle<()>>>, limit: Duration) {
    let deadline = Instant::now() + limit;
    for worker in workers.into_iter().flatten() {
        let name = worker.thread().name().unwrap_or_default().to_owned();
        while !worker.is_finished() && Instant::now() < deadline {
            thread::sleep(CHECK_INTERVAL);
        }
        if !worker.is_finished() {
            warn!(worker = name, "left a background worker that did not stop");
        } else if worker.join().is_err() {
            warn!(worker = name, "background worker stopped after a panic");
        } else {
            info!(worker = name, "stopped background worker");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn a_stuck_worker_is_left_behind_and_the_rest_are_joined() {
        let (release, held) = mpsc::channel::<()>();
        let (left, ended) = mpsc::channel();
        let stuck = thread::spawn(move || {
            let _ = held.recv();
            let _ = left.send(());
        });
        let finished = thread::spawn(|| {});
        let started = Instant::now();
        super::join_all(
            [Some(stuck), None, Some(finished)],
            Duration::from_millis(50),
        );
        assert!(started.elapsed() >= Duration::from_millis(50));
        assert!(ended.try_recv().is_err(), "the stuck worker was waited for");
        drop(release);
        ended
            .recv_timeout(Duration::from_secs(10))
            .expect("the left worker still runs");
    }
}
