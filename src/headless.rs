//! Ohne Display: `zepobox --ohne-display [config.toml]` startet die ganze Box (Kern, Eltern-Seite, Home Assistant)
//! mit einem unsichtbaren Fenster. Für den automatischen Test der Eltern-Seite im Browser (GitHub Actions hat
//! keinen Bildschirm); mit `simulate = true` in der config.toml ohne Lautsprecher, WLAN und Spotify.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
use slint::{EventLoopError, PhysicalSize, PlatformError};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    wake: Condvar,
    quit: AtomicBool,
}

struct Proxy(Arc<Queue>);

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        self.0.wake.notify_all();
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Job) -> Result<(), EventLoopError> {
        self.0.jobs.lock().map_err(|_| EventLoopError::EventLoopTerminated)?.push_back(event);
        self.0.wake.notify_all();
        Ok(())
    }
}

struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    queue: Arc<Queue>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy(self.queue.clone())))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        loop {
            slint::platform::update_timers_and_animations();
            let jobs: Vec<Job> = self.queue.jobs.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default();
            for job in jobs {
                job();
            }
            if self.queue.quit.load(Ordering::SeqCst) {
                return Ok(());
            }
            let wait = slint::platform::duration_until_next_timer_update().unwrap_or(Duration::from_millis(500)).min(Duration::from_millis(500));
            let Ok(guard) = self.queue.jobs.lock() else { return Ok(()) };
            if guard.is_empty() {
                let _ = self.queue.wake.wait_timeout(guard, wait);
            }
        }
    }
}

/// Vor dem ersten Fenster aufrufen
pub fn install() -> anyhow::Result<()> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(PhysicalSize::new(800, 480));
    slint::platform::set_platform(Box::new(Headless { window, queue: Arc::new(Queue::default()) })).map_err(|e| anyhow::anyhow!("{e}"))
}
