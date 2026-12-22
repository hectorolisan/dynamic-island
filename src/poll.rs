use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Thread;
use std::time::Duration;

/// Latest value produced by a background poller, plus a switch to pause it.
pub struct Shared<T> {
    slot: Arc<Mutex<T>>,
    active: Arc<AtomicBool>,
    thread: Thread,
}

impl<T: Clone> Shared<T> {
    pub fn get(&self) -> T {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Paused pollers sample nothing; resuming wakes the thread for a fresh value at once.
    pub fn set_active(&self, on: bool) {
        if !self.active.swap(on, Ordering::Relaxed) && on {
            self.thread.unpark();
        }
    }

    /// Samples again now instead of waiting for the next tick.
    pub fn wake(&self) {
        self.thread.unpark();
    }
}

/// Builds a sampler on its own thread (OS handles may not be `Send`), runs it every `every`
/// while active and repaints when the value changes.
pub fn spawn<T: Default + Clone + PartialEq + Send + 'static, F: FnMut() -> T>(
    ctx: &egui::Context,
    every: Duration,
    active: bool,
    make: impl FnOnce() -> F + Send + 'static,
) -> Shared<T> {
    let slot = Arc::new(Mutex::new(T::default()));
    let active = Arc::new(AtomicBool::new(active));
    let (out, on, ctx) = (slot.clone(), active.clone(), ctx.clone());
    let handle = std::thread::spawn(move || {
        let mut f = make();
        loop {
            if !on.load(Ordering::Relaxed) {
                std::thread::park();
                continue;
            }
            let value = f();
            let old = std::mem::replace(&mut *out.lock().unwrap_or_else(PoisonError::into_inner), value.clone());
            if old != value {
                ctx.request_repaint();
            }
            std::thread::park_timeout(every);
        }
    });
    Shared {
        slot,
        active,
        thread: handle.thread().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    fn wait_until(cond: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn paused_poller_samples_nothing_until_resumed() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let shared = spawn(&egui::Context::default(), Duration::from_secs(60), false, move || {
            move || counter.fetch_add(1, Ordering::Relaxed) + 1
        });
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        shared.set_active(true);
        assert!(wait_until(|| shared.get() == 1), "resume must sample immediately");
    }

    #[test]
    fn repaints_only_when_the_value_changes() {
        for (value, expected) in [(0, 0), (7, 1)] {
            let (calls, repaints) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let (counter, painted) = (calls.clone(), repaints.clone());
            let ctx = egui::Context::default();
            ctx.set_request_repaint_callback(move |_| {
                painted.fetch_add(1, Ordering::Relaxed);
            });
            let _shared = spawn(&ctx, Duration::from_millis(1), true, move || {
                move || {
                    counter.fetch_add(1, Ordering::Relaxed);
                    value
                }
            });
            assert!(wait_until(|| calls.load(Ordering::Relaxed) >= 4));
            assert_eq!(repaints.load(Ordering::Relaxed), expected);
        }
    }
}
