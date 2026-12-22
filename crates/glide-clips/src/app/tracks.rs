use glide_video::media::TrackKind;

use super::{App, SIDECAR};

impl App {
    pub(crate) fn select_text(&mut self, pick: Option<String>) {
        let Some(media) = &mut self.media else { return };
        let ids = media.tracks.selection(&media.selected, TrackKind::Text, pick.as_deref());
        media.sidecar_on = pick.as_deref() == Some(SIDECAR);
        media.cue = None;
        if pick.is_some() {
            media.text_track = pick;
        }
        let for_player: Vec<String> = ids.iter().filter(|id| id.as_str() != SIDECAR).cloned().collect();
        media.selected.clone_from(&ids);
        if let Some(player) = media.player.as_ref().filter(|_| media.loaded == crate::timeline::MAIN) {
            player.select(&for_player);
        }
    }

    pub(crate) fn select_audio(&mut self, pick: &str) {
        let Some(media) = &mut self.media else { return };
        let ids = media.tracks.selection(&media.selected, TrackKind::Audio, Some(pick));
        if let Some(player) = media.player.as_ref().filter(|_| media.loaded == crate::timeline::MAIN) {
            player.select(&ids);
        }
    }

    pub(crate) fn cycle(&mut self, kind: TrackKind) {
        let Some(media) = &self.media else { return };
        let ids: Vec<String> = media.tracks.of(kind).map(|track| track.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        let current = media.selected_of(kind).and_then(|id| ids.iter().position(|known| known == id));
        match kind {
            TrackKind::Text => {
                let next = match current {
                    Some(at) if at + 1 < ids.len() => Some(ids[at + 1].clone()),
                    Some(_) => None,
                    None => Some(ids[0].clone()),
                };
                self.select_text(next);
            }
            TrackKind::Audio => {
                let next = ids[current.map_or(0, |at| (at + 1) % ids.len())].clone();
                self.select_audio(&next);
            }
            TrackKind::Video => {}
        }
    }

    pub(crate) fn toggle_subtitles(&mut self) {
        let Some(media) = &self.media else { return };
        if media.selected_of(TrackKind::Text).is_some() {
            self.select_text(None);
        } else {
            let first = media.text_track.clone().or_else(|| media.text_tracks().first().map(|track| track.id.clone()));
            if first.is_some() {
                self.select_text(first);
            }
        }
    }

    pub(crate) fn apply_remembered_tracks(&mut self) {
        let Some(media) = &self.media else { return };
        let Some(entry) = media.remembered.clone() else { return };
        let audio = entry.audio.as_deref().and_then(|language| {
            media
                .tracks
                .of(TrackKind::Audio)
                .find(|track| track.language.as_deref() == Some(language))
                .map(|track| track.id.clone())
        });
        let text = entry.text.as_deref().and_then(|wanted| {
            media
                .tracks
                .of(TrackKind::Text)
                .find(|track| track.language.as_deref() == Some(wanted) || track.id == wanted)
                .map(|track| track.id.clone())
        });
        if let Some(id) = audio {
            self.select_audio(&id);
        }
        if entry.subtitles == Some(false) {
            self.select_text(None);
        } else if let Some(id) = text {
            self.select_text(Some(id));
        }
    }
}
