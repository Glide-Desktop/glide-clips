use glide_sdk::theme::TextStyle;
use glide_sdk::widget::{
    self as ui,
    player::{clock, glass_disc},
};
use glide_video::info::Hdr;
use glide_video::media::TrackKind;
use iced::widget::{button, column, container, row};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding};

use crate::app::{App, Message};
use crate::i18n::{self, Key};
use crate::icons::Icon;
use crate::view::glass_panel;
use crate::view::player::ink;

#[must_use]
pub fn primaries(colorimetry: Option<&str>, hdr: Hdr) -> String {
    let lower = colorimetry.unwrap_or_default().to_ascii_lowercase();
    let named = if lower.starts_with("bt2020") || lower.starts_with("bt2100") {
        Some("BT.2020")
    } else if lower.starts_with("bt709") {
        Some("BT.709")
    } else if lower.starts_with("bt601") || lower.starts_with("smpte170m") {
        Some("BT.601")
    } else if lower.starts_with("srgb") || lower.starts_with("sycc") {
        Some("sRGB")
    } else {
        None
    };
    match (named, colorimetry) {
        (Some(name), _) => name.to_string(),
        (None, Some(raw)) if !raw.is_empty() => raw.to_string(),
        _ => if hdr == Hdr::Sdr { "BT.709" } else { "BT.2020" }.to_string(),
    }
}

#[must_use]
pub fn inspector_rows(app: &App) -> Vec<(String, String)> {
    let Some(media) = &app.media else { return Vec::new() };
    let lang = app.lang;
    let mut rows = vec![(app.t(Key::File).to_string(), media.title.clone())];
    let Some(info) = &media.info else { return rows };
    let mut size = Vec::new();
    if let Some(bytes) = info.bytes {
        size.push(i18n::bytes(lang, bytes));
    }
    if let Some(duration) = info.duration {
        size.push(clock(duration, true));
    }
    if !size.is_empty() {
        rows.push((app.t(Key::Size).into(), size.join(" · ")));
    }
    if let Some(video) = &info.video {
        let fps = i18n::decimal(lang, video.fps, 2);
        let depth = if video.depth >= 10 {
            format!(
                " {}",
                if video.codec.contains("10") {
                    String::new()
                } else {
                    format!("· {} {}", video.depth, lang.pick("біт", "bit"))
                }
            )
        } else {
            String::new()
        };
        rows.push((
            app.t(Key::Video).into(),
            format!("{} · {} × {} · {fps} {}{depth}", video.codec, video.width, video.height, lang.pick("к/с", "fps")),
        ));
        let primaries = primaries(video.colorimetry.as_deref(), video.hdr);
        let colour = match video.hdr {
            Hdr::Hdr10 => format!("{primaries} · PQ (HDR10) → SDR"),
            Hdr::Hlg => format!("{primaries} · HLG → SDR"),
            Hdr::Sdr => primaries,
        };
        rows.push((app.t(Key::Colour).into(), colour));
    }
    if let Some(bitrate) = info.bitrate() {
        rows.push((
            app.t(Key::Bitrate).into(),
            format!("{} {}", i18n::decimal(lang, f64::from(bitrate) / 1_000_000.0, 1), lang.pick("Мбіт/с", "Mbit/s")),
        ));
    }
    let chosen = media.selected_of(TrackKind::Audio).and_then(|id| media.tracks.get(id));
    if let Some(audio) = info.audio.first() {
        let language = chosen
            .and_then(|track| crate::menus::language(track.language.as_deref(), lang))
            .or_else(|| crate::menus::language(audio.language.as_deref(), lang));
        let channels = match audio.channels {
            6 => "5.1".to_string(),
            8 => "7.1".to_string(),
            2 => lang.pick("стерео", "stereo").to_string(),
            1 => lang.pick("моно", "mono").to_string(),
            other => other.to_string(),
        };
        let mut line = format!("{} {channels}", audio.codec);
        if audio.bitrate > 0 {
            line = format!("{line} · {} {}", audio.bitrate / 1000, lang.pick("кбіт/с", "kbit/s"));
        }
        if let Some(language) = language {
            line = format!("{line}, {}", language.to_lowercase());
        }
        rows.push((app.t(Key::Sound).into(), line));
    }
    let decoder = media.player.as_ref().and_then(glide_video::player::Player::decoder);
    if let Some((name, hardware)) = decoder {
        rows.push((
            app.t(Key::Decoder).into(),
            format!("{name} · {}", app.t(if hardware { Key::Hardware } else { Key::Software })),
        ));
    }
    if let Some(dropped) = media.player.as_ref().and_then(glide_video::player::Player::dropped) {
        rows.push((app.t(Key::Dropped).into(), app.t(Key::Frames).replace("{n}", &dropped.to_string())));
    }
    rows
}

#[must_use]
pub fn inspector(app: &App) -> Element<'_, Message> {
    let rows = inspector_rows(app);
    let grid = rows.into_iter().fold(column![].spacing(3), |grid, (key, value)| {
        let hardware = value.ends_with(app.t(Key::Hardware));
        grid.push(
            row![
                ui::text(key, TextStyle { size_px: 11.5, line_height_px: 16.0, ..TextStyle::CAP })
                    .color(Color { a: 0.62, ..ink() })
                    .width(84),
                ui::text(value, TextStyle { size_px: 11.5, line_height_px: 16.0, ..TextStyle::CAP })
                    .color(if hardware { Color::from_rgb8(0x62, 0xd6, 0x9b) } else { ink() })
                    .wrapping(ui::Wrapping::WordOrGlyph)
                    .width(Fill),
            ]
            .spacing(10),
        )
    });
    let head = row![
        ui::text(app.t(Key::InspectorTitle), TextStyle::HEAD).color(ink()).width(Fill),
        glass_disc(Icon::Close, 24.0, false, Some(Message::Inspector(false))),
    ]
    .align_y(Alignment::Center);
    let copy = button(
        row![ui::icon(Icon::Copy, 14.0, ink()), ui::text(app.t(Key::CopyAll), TextStyle::CAP).color(ink())]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([4.0, 10.0])
    .on_press(Message::CopyInspector)
    .style(|_, _| button::Style {
        background: Some(Background::Color(Color { a: 0.12, ..Color::WHITE })),
        border: Border { radius: 8.0.into(), ..Border::default() },
        ..button::Style::default()
    });
    let panel = glass_panel(column![head, grid, copy].spacing(8).width(300), Padding::from([12.0, 14.0]));
    container(panel).width(Fill).height(Fill).align_x(Alignment::End).padding(Padding::from([60.0, 14.0])).into()
}
