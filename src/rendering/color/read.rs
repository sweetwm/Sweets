use smithay::backend::renderer::sync::SyncPoint;

use crate::rendering::SceneRenderElement;

pub(super) struct SceneRead<L = Vec<SceneRenderElement>> {
    sync: SyncPoint,
    source: Option<L>,
}

impl<L> SceneRead<L> {
    pub(super) fn new(sync: SyncPoint, source: L) -> Self {
        Self {
            sync,
            source: Some(source),
        }
    }

    pub(super) fn is_ready(&self) -> bool {
        self.sync.is_reached()
    }
}

impl<L> Drop for SceneRead<L> {
    fn drop(&mut self) {
        // client release points must survive GPU reads, including failed frame submission
        if !self.is_ready() && self.sync.wait().is_err() {
            tracing::debug!("retrying interrupted HDR scene retirement");
            while self.sync.wait().is_err() {
                std::thread::yield_now();
            }
        }
        self.source.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::sync::{Fence, Interrupted};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    #[derive(Debug)]
    struct TestFence {
        ready: Arc<AtomicBool>,
        waits: Arc<AtomicUsize>,
        interrupt: AtomicBool,
    }
    impl Fence for TestFence {
        fn is_signaled(&self) -> bool {
            self.ready.load(Ordering::SeqCst)
        }
        fn wait(&self) -> Result<(), Interrupted> {
            self.waits.fetch_add(1, Ordering::SeqCst);
            if self.interrupt.swap(false, Ordering::SeqCst) {
                return Err(Interrupted);
            }
            self.ready.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn is_exportable(&self) -> bool {
            false
        }
        fn export(&self) -> Option<std::os::fd::OwnedFd> {
            None
        }
    }
    struct Source {
        released: Arc<AtomicBool>,
        ready: Arc<AtomicBool>,
        early: Arc<AtomicBool>,
    }
    impl Drop for Source {
        fn drop(&mut self) {
            self.early
                .store(!self.ready.load(Ordering::SeqCst), Ordering::SeqCst);
            self.released.store(true, Ordering::SeqCst);
        }
    }
    #[test]
    fn scene_reads_keep_sources_without_waiting_and_drain_safely_on_retirement() {
        for (reached, interrupt) in [(true, false), (false, false), (false, true)] {
            let ready = Arc::new(AtomicBool::new(false));
            let waits = Arc::new(AtomicUsize::new(0));
            let released = Arc::new(AtomicBool::new(false));
            let early = Arc::new(AtomicBool::new(false));
            let lease = SceneRead::new(
                SyncPoint::from(TestFence {
                    ready: ready.clone(),
                    waits: waits.clone(),
                    interrupt: AtomicBool::new(interrupt),
                }),
                Source {
                    released: released.clone(),
                    ready: ready.clone(),
                    early: early.clone(),
                },
            );
            assert!(!lease.is_ready());
            assert!(!released.load(Ordering::SeqCst));
            assert_eq!(waits.load(Ordering::SeqCst), 0);
            ready.store(reached, Ordering::SeqCst);
            drop(lease);
            assert!(ready.load(Ordering::SeqCst));
            assert!(released.load(Ordering::SeqCst));
            assert!(!early.load(Ordering::SeqCst));
            assert_eq!(
                waits.load(Ordering::SeqCst),
                usize::from(!reached) + usize::from(interrupt)
            );
        }
    }
}
