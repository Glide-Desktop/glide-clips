use std::path::{Path, PathBuf};

use glide_sdk::Shell;
use glide_sdk::glide_app::menubar::Handles;
use glide_video::player::Playback;
use iced::Task;

use crate::app::{App, Message, Mode, uri_of};
use crate::i18n::Key;

#[must_use]
pub fn user_dir(key: &str, fallback: &str) -> Option<PathBuf> {
    let home = glide_config::home()?;
    let text = std::fs::read_to_string(glide_config::config_home()?.join("user-dirs.dirs")).unwrap_or_default();
    let found = text.lines().map(str::trim).filter(|line| !line.starts_with('#')).find_map(|line| {
        let (name, value) = line.split_once('=')?;
        if name.trim() != key {
            return None;
        }
        let value = value.trim().trim_matches('"');
        if let Some(rest) = value.strip_prefix("$HOME") {
            Some(home.join(rest.trim_start_matches('/')))
        } else {
            value.starts_with('/').then(|| PathBuf::from(value))
        }
    });
    Some(found.unwrap_or_else(|| home.join(fallback)))
}

impl App {
    pub(super) fn attach(&mut self, handles: Option<Handles>) -> Task<Message> {
        self.handles = Some(handles);
        let drops = handles.map_or_else(Task::none, |handles| {
            Task::run(glide_video::drop_target::events(&handles, "glide-clips"), Message::Dropped)
        });
        let opened = match self.pending.take() {
            Some((uri, path)) => self.open_uri(uri, path),
            None => Task::none(),
        };
        Task::batch([drops, opened])
    }

    pub(super) fn choose_subtitle(&self) -> Task<Message> {
        self.pick(
            glide_sdk::chooser::Purpose::Open,
            self.t(Key::AddFromFile).trim_end_matches('…'),
            self.media
                .as_ref()
                .and_then(|media| media.path.as_ref())
                .and_then(|path| path.parent())
                .map(Path::to_path_buf),
            Message::SubtitleChosen,
        )
    }

    pub(super) fn retry(&mut self) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        let (uri, path) = (media.uri.clone(), media.path.clone());
        self.open_uri(uri, path)
    }

    pub(super) fn confirm_address(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.open_in_trim = false;
        let Some(address) = self.address.take().map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
        else {
            return Task::none();
        };
        if let Some(path) =
            glide_sdk::chooser::uri_path(&address).or_else(|| address.starts_with('/').then(|| PathBuf::from(&address)))
        {
            return self.open_path(path, shell);
        }
        self.open_uri(address, None)
    }

    pub(crate) fn open_uri(&mut self, uri: String, path: Option<PathBuf>) -> Task<Message> {
        self.open(uri, path)
    }

    pub(crate) fn open_path(&mut self, path: PathBuf, shell: &mut Shell<Message>) -> Task<Message> {
        if path.is_dir() || !path.exists() {
            shell.toast(self.t(Key::DropUnsupported));
            return Task::none();
        }
        self.open_uri(uri_of(&path), Some(path))
    }

    pub(super) fn pick(
        &self, purpose: glide_sdk::chooser::Purpose, title: &str, folder: Option<PathBuf>,
        done: fn(Option<PathBuf>) -> Message,
    ) -> Task<Message> {
        let ask = glide_sdk::chooser::Ask {
            purpose,
            title: title.to_string(),
            accept: self.t(Key::Choose).into(),
            name: None,
            folder,
        };
        let receiver = glide_sdk::chooser::spawn(ask);
        Task::perform(async move { receiver.await.ok() }, move |chosen| match chosen {
            Some(glide_sdk::chooser::Chosen::Paths(paths)) => done(paths.into_iter().next()),
            _ => done(None),
        })
    }

    pub(super) fn choose(&self) -> Task<Message> {
        self.pick(
            glide_sdk::chooser::Purpose::Open,
            self.t(Key::ChooseVideo),
            user_dir("XDG_VIDEOS_DIR", "Videos"),
            Message::Chosen,
        )
    }

    fn reopen(&self) -> Option<(String, Option<PathBuf>, crate::app::Reopen)> {
        let media = self.media.as_ref()?;
        let reopen =
            crate::app::Reopen { subtitle: media.suburi.clone(), keep_pitch: media.keep_pitch, rate: Some(media.rate) };
        Some((media.uri.clone(), media.path.clone(), reopen))
    }

    pub(super) fn reload(&mut self) {
        let Some(media) = &self.media else { return };
        if media.live {
            if let Some((uri, path, reopen)) = self.reopen() {
                let opened = self.open_with(uri, path, &reopen);
                self.queued.push(opened);
            }
            return;
        }
        let play = media.playing() || media.handoff.is_some_and(|(_, play)| play);
        let (loaded, position) = (media.loaded, media.position);
        self.switch_to(loaded, position, play);
    }

    pub(super) fn reopen_with_subtitle(&mut self, subtitle: &Path) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        let uri = uri_of(subtitle);
        media.suburi = Some(uri.clone());
        if crate::app::read_by_app(&uri) {
            media.sidecar_lines.clear();
            media.tracks.retain(|track| track.id != crate::app::SIDECAR);
            return self.load_sidecar(uri);
        }
        media.prefer_external = true;
        if media.loaded == crate::timeline::MAIN {
            self.reload();
            if let Some(media) = &mut self.media {
                media.restore = None;
            }
        }
        Task::none()
    }

    pub(super) fn reopen_sound_only(&mut self) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        media.failure = None;
        media.sound_only = true;
        let options = glide_video::player::Options {
            video: false,
            volume: media.volume,
            ..glide_video::player::Options::default()
        };
        match glide_video::player::Player::open(&media.uri, &options) {
            Ok(player) => {
                let events = player.events();
                self.generation += 1;
                let generation = self.generation;
                media.feed = generation;
                media.loaded = crate::timeline::MAIN;
                media.handoff = None;
                media.seeking = None;
                media.next_seek = None;
                media.player = Some(player);
                media.playback = Playback::Stopped;
                media.playing_since_open = false;
                Task::run(events, move |event| Message::Player(generation, event))
            }
            Err(failure) => {
                media.failure = Some(failure);
                Task::none()
            }
        }
    }

    pub(super) fn dropped(
        &mut self, dropped: glide_video::drop_target::Dropped, shell: &mut Shell<Message>,
    ) -> Task<Message> {
        use glide_video::drop_target::Dropped;
        let entries = match dropped {
            Dropped::Hover(hover) => {
                self.dropping = hover.is_some();
                return Task::none();
            }
            Dropped::Uris(uris, _) => uris,
            Dropped::Text(text, _) => text.lines().map(str::trim).map(str::to_string).collect(),
        };
        self.dropping = false;
        let Some(target) = entries.iter().find_map(|entry| dropped_target(entry)) else {
            shell.toast(self.t(Key::DropUnsupported));
            return Task::none();
        };
        match target {
            (_, Some(path)) if matches!(self.mode, Mode::Clips { .. }) && self.media.is_some() => {
                Self::probe_clip(path)
            }
            (_, Some(path)) => self.open_path(path, shell),
            (uri, None) => self.open_uri(uri, None),
        }
    }
}

#[must_use]
pub fn dropped_target(entry: &str) -> Option<(String, Option<PathBuf>)> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    if entry.starts_with("file:") {
        let path = glide_sdk::chooser::uri_path(entry)?;
        return path.is_file().then(|| (uri_of(&path), Some(path)));
    }
    if entry.starts_with('/') {
        let path = PathBuf::from(entry);
        return path.is_file().then(|| (uri_of(&path), Some(path)));
    }
    let scheme = entry.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase())?;
    matches!(scheme.as_str(), "http" | "https" | "rtsp" | "rtsps" | "rtmp" | "mms" | "srt" | "udp" | "rtp")
        .then(|| (entry.to_string(), None))
}
