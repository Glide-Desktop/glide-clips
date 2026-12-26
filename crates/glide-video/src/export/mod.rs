mod elements;
mod job;
mod remux;
#[cfg(test)]
mod tests;
mod transcode;

use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use futures_channel::mpsc::{UnboundedReceiver, unbounded};

use remux::remux;
use transcode::transcode;

pub use elements::encoder_names;
pub use job::{
    AUDIO_KBPS, Codec, Job, Quality, Segment, Transform, Turn, container_of, estimate, extension, lossless_possible,
    target_size, unique,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Fraction(f64),
    Hardware(bool),
    Done(PathBuf),
    Failed(String),
    Cancelled,
}

pub struct Handle {
    cancel: Arc<AtomicBool>,
    output: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn stop(self, limit: Duration) {
        self.cancel();
        let Some(thread) = self.thread else { return };
        let deadline = Instant::now() + limit;
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                let _ = std::fs::remove_file(&self.output);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[must_use]
pub fn spawn(job: Job) -> (Handle, UnboundedReceiver<Progress>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = unbounded();
    let flag = cancel.clone();
    let refused = sender.clone();
    let target = job.output.clone();
    let spawned = std::thread::Builder::new().name("glide-video-export".into()).spawn(move || {
        let output = job.output.clone();
        let outcome = if job.lossless { remux(&job, &flag, &sender) } else { transcode(&job, &flag, &sender) };
        let last = match outcome {
            Ok(()) if flag.load(Ordering::Relaxed) => {
                let _ = std::fs::remove_file(&output);
                Progress::Cancelled
            }
            Ok(()) => Progress::Done(output),
            Err(err) => {
                let _ = std::fs::remove_file(&output);
                if flag.load(Ordering::Relaxed) { Progress::Cancelled } else { Progress::Failed(err) }
            }
        };
        let _ = sender.unbounded_send(last);
    });
    if let Err(err) = &spawned {
        tracing::warn!("could not start the export: {err}");
        let _ = refused.unbounded_send(Progress::Failed(err.to_string()));
    }
    (Handle { cancel, output: target, thread: spawned.ok() }, receiver)
}
