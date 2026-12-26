mod launch;
mod media;
mod messages;
mod opening;
mod placing;
mod playback;
mod recents;
mod subtitles;
#[cfg(test)]
mod tests;
mod tracks;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glide_sdk::glide_app::menubar::Handles;
use glide_sdk::glide_theme::Accent;
use glide_sdk::{Lang, Paint};
use glide_video::export::{self, Codec, Quality};
use glide_video::frames::{self, Grabber};
use glide_video::surface::Surface;
use glide_video::window_traits;
use iced::Task;

use crate::i18n::Key;
use crate::memory::{Memory, Saver};
use crate::ocr;

pub use launch::LaunchArgs;
pub use media::{Aspect, Media, title_of};
pub use messages::Message;
pub use opening::Reopen;
pub use placing::{PIP_LEAST, WINDOW_LEAST};
pub use recents::Recent;
pub(crate) use recents::make_cover;
pub use subtitles::{SIDECAR, player_subtitle, read_by_app, read_sidecar, sidecar, sidecar_language, sidecar_track};

pub const IDLE: Duration = Duration::from_secs(2);
pub const STRIP: usize = 12;
pub const FRAMES_KEPT: usize = 48;
pub const SEEK_PATIENCE: Duration = Duration::from_secs(2);
const STRIP_WIDTH: u32 = 160;
pub const BUCKETS: u32 = 400;
pub const CHAPTER_TAG: u64 = 1 << 40;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Play,
    Trim { start: f32, end: f32, head: f32 },
    Clips { dragging: Option<usize> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ocr {
    Busy,
    Lines(Vec<ocr::Line>),
    Missing,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportForm {
    pub name: String,
    pub folder: PathBuf,
    pub videos: PathBuf,
    pub quality: Quality,
    pub codec: Codec,
    pub lossless: bool,
}

pub enum Exporting {
    Form(ExportForm),
    Running { id: u64, handle: export::Handle, progress: f64, started: Instant, hardware: bool, name: String },
    Done(PathBuf),
}

pub struct Chrome {
    pub shown: bool,
    pub moved: Instant,
    pub pointer: iced::Point,
}

#[allow(clippy::struct_excessive_bools)] // Independent window switches (inspector, drop hover, picture-in-picture)
pub struct App {
    pub paint: Paint,
    pub dark: Paint,
    pub lang: Lang,
    pub window: glide_sdk::window::Window,
    pub handles: Option<Option<Handles>>,
    pub surface: Option<Surface>,
    pub pending: Option<(String, Option<PathBuf>)>,
    pub memory: Memory,
    pub saver: Saver,
    pub recents: Vec<Recent>,
    pub media: Option<Media>,
    pub mode: Mode,
    pub chrome: Chrome,
    pub remaining: bool,
    pub address: Option<String>,
    pub exporting: Option<Exporting>,
    pub inspector: bool,
    pub ocr: Option<(u64, Ocr)>,
    pub mpris: Option<glide_video::mpris::Server>,
    pub generation: u64,
    pub track: u64,
    pub accent: Accent,
    pub tick: Option<(Instant, Duration)>,
    pub saved_at: Instant,
    pub export_done_at: Option<Instant>,
    pub dock: glide_sdk::system::Dock,
    pub clipboard: Option<glide_video::clipboard::Clipboard>,
    pub dropping: bool,
    pub hovered_clip: Option<usize>,
    pub queued: Vec<Task<Message>>,
    pub pip: bool,
    pub on_top: bool,
    pub aspect_sent: Option<(u32, u32)>,
    pub blur_sent: Option<Vec<window_traits::Region>>,
    pub open_in_trim: bool,
}

async fn work<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("glide-clips-work".into()).spawn(move || {
        let _ = sender.send(job());
    });
    drop(spawned);
    receiver.await.ok()
}

pub(crate) fn later<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static, done: impl Fn(T) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(work(job), move |result| result.map_or(Message::Ignore, &done))
}

#[must_use]
pub fn uri_of(path: &Path) -> String {
    glide_video::gstreamer::glib::filename_to_uri(path, None)
        .map_or_else(|_| format!("file://{}", path.to_string_lossy()), |uri| uri.to_string())
}

#[must_use]
pub fn is_playable(path: &Path) -> bool {
    let Some(extension) = path.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase()) else {
        return false;
    };
    matches!(
        extension.as_str(),
        "mp4"
            | "m4v"
            | "mov"
            | "mkv"
            | "webm"
            | "avi"
            | "flv"
            | "3gp"
            | "ts"
            | "m2ts"
            | "mts"
            | "ogv"
            | "ogg"
            | "wmv"
            | "asf"
            | "mxf"
            | "mpg"
            | "mpeg"
            | "vob"
            | "mp3"
            | "m4a"
            | "aac"
            | "flac"
            | "wav"
            | "opus"
            | "oga"
            | "mka"
            | "wma"
            | "alac"
            | "aiff"
            | "m3u8"
            | "mpd"
    )
}

impl App {
    #[must_use]
    pub fn t(&self, key: Key) -> &'static str {
        key.text(self.lang)
    }

    pub(crate) fn request_strip(&mut self) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        let length = media.timeline.total();
        if length.is_zero() || media.path.is_none() {
            return Task::none();
        }
        let places: Vec<(usize, Duration)> = frames::strip_times(length, STRIP)
            .into_iter()
            .filter_map(|at| {
                let (index, source) = media.timeline.locate(at)?;
                Some((media.timeline.clips.get(index)?.from, source))
            })
            .collect();
        media.strip = vec![None; STRIP];
        media.frames.clear();
        media.frame_order.clear();
        media.grabbers.clear();
        let generation = media.generation;
        let mut tasks = Vec::new();
        for from in media.timeline.sources() {
            let wanted: Vec<(u64, Duration)> = places
                .iter()
                .filter(|(source, _)| *source == from)
                .map(|(source, time)| (*source as u64, *time))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let (grabber, results) = Grabber::spawn(media.timeline.uri(from, &media.uri), STRIP_WIDTH);
            grabber.request(wanted, false);
            tasks.push(Task::run(results, move |frame| Message::Strip(generation, frame)));
        }
        Task::batch(tasks)
    }

    pub(crate) fn request_chapters(&mut self) {
        let Some(media) = self.media.as_ref().filter(|media| media.path.is_some()) else { return };
        let wanted = media
            .chapters
            .iter()
            .enumerate()
            .map(|(index, chapter)| (CHAPTER_TAG + index as u64, chapter.start + Duration::from_secs(2)))
            .collect();
        let generation = media.generation;
        let (grabber, results) = Grabber::spawn(&media.uri, STRIP_WIDTH);
        grabber.request(wanted, false);
        self.queued.push(Task::run(results, move |frame| Message::Frame(generation, frame)));
    }
}
