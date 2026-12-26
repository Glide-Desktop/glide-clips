use std::time::{Duration, Instant};

use glide_video::media::Failure;
use glide_video::player::Player;

use super::App;
use crate::i18n::Key;

impl App {
    pub fn publish(&mut self) {
        let Some(server) = &mut self.mpris else { return };
        let state = match &self.media {
            Some(media) => glide_video::mpris::State {
                status: Some(media.playback),
                track: self.track,
                title: media.info.as_ref().and_then(|info| info.title.clone()).unwrap_or_else(|| media.title.clone()),
                artist: media
                    .chapter()
                    .and_then(|index| media.chapters.get(index).map(|chapter| (index, chapter)))
                    .map(|(index, chapter)| {
                        Key::ChapterLine
                            .text(self.lang)
                            .replace("{n}", &(index + 1).to_string())
                            .replace("{title}", &chapter.title)
                    })
                    .or_else(|| media.info.as_ref().and_then(|info| info.artist.clone()))
                    .unwrap_or_default(),
                album: media.info.as_ref().and_then(|info| info.album.clone()).unwrap_or_default(),
                art: media.art.clone(),
                length: media.duration.filter(|_| !media.live),
                position: media.position,
                rate: media.rate,
                volume: media.volume,
                chapters: media.chapters.len() > 1,
            },
            None => glide_video::mpris::State::default(),
        };
        server.update(state);
    }

    pub(crate) fn with_player(&self, act: impl FnOnce(&Player)) {
        if let Some(player) = self.media.as_ref().and_then(|media| media.player.as_ref()) {
            act(player);
        }
    }

    pub(crate) fn set_playing(&mut self, play: bool) {
        let Some(media) = &mut self.media else { return };
        if play && media.failure.as_ref().is_some_and(|failure| !matches!(failure, Failure::Missing { .. })) {
            return;
        }
        let pausing = !play && media.playing();
        let edited = media.timeline.edited();
        let restart = play
            && if edited {
                media.at() >= media.timeline.total().saturating_sub(Duration::from_millis(50))
            } else {
                media.duration.is_some_and(|length| media.position + Duration::from_millis(250) >= length)
            };
        if restart {
            self.seek_timeline(Duration::ZERO, true);
        }
        let Some(media) = &mut self.media else { return };
        if let Some((at, _)) = media.handoff {
            media.handoff = Some((at, play));
        }
        if let Some(player) = &media.player {
            if play {
                player.play();
            } else {
                player.pause();
            }
        }
        self.chrome.moved = Instant::now();
        self.chrome.shown = true;
        if pausing {
            self.remember();
        }
    }

    pub(crate) fn seek_timeline(&mut self, at: Duration, accurate: bool) {
        self.drag_to(at, accurate);
        self.tell_seeked();
    }

    pub(crate) fn tell_seeked(&self) {
        if let (Some(server), Some(media)) = (&self.mpris, &self.media) {
            server.seeked(media.position);
        }
    }

    pub(crate) fn drag_to(&mut self, at: Duration, accurate: bool) {
        let Some(media) = &mut self.media else { return };
        let (index, source) = if media.timeline.edited() {
            match media.timeline.locate(at) {
                Some(found) => found,
                None => return,
            }
        } else {
            (0, at.min(media.duration.unwrap_or(at)))
        };
        let from = media.timeline.clips.get(index).map_or(crate::timeline::MAIN, |clip| clip.from);
        media.clip = index;
        media.position = source;
        media.cue = None;
        if from == media.loaded {
            media.seek(source, accurate);
        } else {
            let play = media.playing() || media.handoff.is_some_and(|(_, play)| play);
            self.switch_to(from, source, play);
        }
    }

    pub(crate) fn skip(&mut self, seconds: i32) {
        let Some(media) = &self.media else { return };
        let at = media.at();
        let target = if seconds < 0 {
            at.saturating_sub(Duration::from_secs(u64::from(seconds.unsigned_abs())))
        } else {
            at + Duration::from_secs(seconds as u64)
        };
        let target = target.min(media.length());
        self.seek_timeline(target, false);
    }

    pub(crate) fn frame_length(&self) -> Duration {
        let fps = self
            .media
            .as_ref()
            .and_then(|media| media.info.as_ref())
            .and_then(|info| info.video.as_ref())
            .map_or(25.0, |video| video.fps);
        Duration::from_secs_f64(1.0 / fps.max(1.0))
    }

    pub(crate) fn set_rate(&mut self, rate: f64) {
        let Some(media) = &mut self.media else { return };
        media.rate = rate;
        if let Some(player) = &mut media.player {
            player.set_rate(rate);
        }
        self.publish();
    }

    pub(crate) fn set_volume(&mut self, volume: f64) {
        let Some(media) = &mut self.media else { return };
        media.volume = volume.clamp(0.0, 1.0);
        media.muted = false;
        if let Some(player) = &media.player {
            player.set_volume(media.volume);
            player.set_muted(false);
        }
    }
}
