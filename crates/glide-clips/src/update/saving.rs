use std::path::PathBuf;
use std::time::Instant;

use glide_sdk::Shell;
use glide_video::export::{self, Progress};
use glide_video::media::Kind;
use iced::Task;

use super::user_dir;
use crate::app::{App, ExportForm, Exporting, Message};
use crate::i18n::Key;

impl App {
    pub(super) fn choose_export_folder(&self) -> Task<Message> {
        let folder = match &self.exporting {
            Some(Exporting::Form(form)) => Some(form.folder.clone()),
            _ => None,
        };
        self.pick(glide_sdk::chooser::Purpose::Folder, self.t(Key::Where), folder, |path| {
            path.map_or(Message::Ignore, Message::ExportFolderChosen)
        })
    }

    pub(super) fn export_cancel(&mut self) {
        if let Some(Exporting::Running { handle, .. }) = self.exporting.take() {
            handle.cancel();
        }
        self.dock.progress(None);
    }

    pub(super) fn edit_form(&mut self, change: impl FnOnce(&mut ExportForm)) {
        if let Some(Exporting::Form(form)) = &mut self.exporting {
            change(form);
        }
    }

    pub(super) fn export_open(&mut self) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        if media.path.is_none() || media.live || matches!(self.exporting, Some(Exporting::Running { .. })) {
            return Task::none();
        }
        self.set_playing(false);
        let media = self.media.as_ref().expect("checked above");
        let stem = media.stem();
        let name = if media.timeline.edited() { format!("{stem} — {}", self.t(Key::Trimmed)) } else { stem };
        let short = media.video_size().map_or(1080, |(width, height)| width.min(height));
        let quality = if media.kind == Kind::Audio {
            export::Quality::AudioOnly
        } else if short >= 2000 {
            export::Quality::P2160
        } else if short >= 1000 {
            export::Quality::P1080
        } else {
            export::Quality::P720
        };
        let folder = user_dir("XDG_VIDEOS_DIR", "Videos").unwrap_or_else(|| PathBuf::from("/tmp"));
        self.exporting = Some(Exporting::Form(ExportForm {
            name,
            videos: folder.clone(),
            folder,
            quality,
            codec: export::Codec::H264,
            lossless: false,
        }));
        Task::none()
    }

    pub(super) fn export_start(&mut self) -> Task<Message> {
        let Some(Exporting::Form(form)) = &self.exporting else { return Task::none() };
        let Some(media) = &self.media else { return Task::none() };
        let segments = media.timeline.segments(&media.uri);
        let lossless = form.lossless && export::lossless_possible(&segments);
        let (width, height) = media.video_size().unwrap_or((0, 0));
        let mut job = export::Job {
            segments,
            output: PathBuf::new(),
            quality: form.quality,
            codec: form.codec,
            lossless,
            source_width: width,
            source_height: height,
        };
        let _ = std::fs::create_dir_all(&form.folder);
        let name = form.name.trim().to_string();
        let name = if name.is_empty() { media.title.clone() } else { name };
        job.output = export::unique(&form.folder, &name, export::extension(&job));
        let file = job.output.file_name().map_or_else(String::new, |file| file.to_string_lossy().into_owned());
        let (handle, receiver) = export::spawn(job);
        self.generation += 1;
        let id = self.generation;
        self.exporting = Some(Exporting::Running {
            id,
            handle,
            progress: 0.0,
            started: Instant::now(),
            hardware: false,
            name: file,
        });
        self.dock.progress(Some(0.0));
        Task::run(receiver, move |progress| Message::ExportProgress(id, progress))
    }

    pub(super) fn export_progress(
        &mut self, job: u64, progress: Progress, shell: &mut Shell<Message>,
    ) -> Task<Message> {
        if !matches!(&self.exporting, Some(Exporting::Running { id, .. }) if *id == job) {
            return Task::none();
        }
        match progress {
            Progress::Fraction(fraction) => {
                if let Some(Exporting::Running { progress, .. }) = &mut self.exporting {
                    *progress = fraction;
                }
                self.dock.progress(Some(fraction));
            }
            Progress::Hardware(on) => {
                if let Some(Exporting::Running { hardware, .. }) = &mut self.exporting {
                    *hardware = on;
                }
            }
            Progress::Done(path) => {
                self.exporting = Some(Exporting::Done(path));
                self.export_done_at = Some(Instant::now());
                self.dock.progress(None);
            }
            Progress::Failed(reason) => {
                tracing::warn!("export failed: {reason}");
                self.exporting = None;
                self.dock.progress(None);
                shell.toast(self.t(Key::ExportFailed));
            }
            Progress::Cancelled => {
                self.exporting = None;
                self.dock.progress(None);
            }
        }
        Task::none()
    }
}
