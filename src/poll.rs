use eframe::egui;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Latest value produced by a background poller.
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T: Clone> Shared<T> {
    pub fn get(&self) -> T {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Builds a sampler on its own thread (OS handles may not be `Send`), runs it every `every`
/// and repaints when a value lands.
pub fn spawn<T: Default + Send + 'static, F: FnMut() -> T>(
    ctx: &egui::Context,
    every: Duration,
    make: impl FnOnce() -> F + Send + 'static,
) -> Shared<T> {
    let slot = Arc::new(Mutex::new(T::default()));
    let (out, ctx) = (slot.clone(), ctx.clone());
    std::thread::spawn(move || {
        let mut f = make();
        loop {
            let value = f();
            *out.lock().unwrap_or_else(PoisonError::into_inner) = value;
            ctx.request_repaint();
            std::thread::sleep(every);
        }
    });
    Shared(slot)
}
