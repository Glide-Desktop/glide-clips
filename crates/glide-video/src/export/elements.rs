use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;

use super::Codec;

pub(super) fn make(name: &str) -> Result<gst::Element, String> {
    gst::ElementFactory::make(name).build().map_err(|_| format!("missing element {name}"))
}

pub(super) fn first_of(names: &[&str]) -> Result<gst::Element, String> {
    names
        .iter()
        .find_map(|name| gst::ElementFactory::make(name).build().ok())
        .ok_or_else(|| format!("none of {names:?}"))
}

#[must_use]
pub fn encoder_names(codec: Codec) -> &'static [&'static str] {
    match codec {
        Codec::H264 => &["vah264enc", "x264enc", "openh264enc"],
        Codec::Hevc => &["vah265enc", "x265enc"],
        Codec::Av1 => &["vaav1enc", "svtav1enc", "av1enc"],
    }
}

pub(super) fn video_encoder(codec: Codec, kbps: u32) -> Result<(gst::Element, bool), String> {
    let encoder = first_of(encoder_names(codec))?;
    let name = encoder.factory().map(|factory| factory.name().to_string()).unwrap_or_default();
    let hardware = name.starts_with("va");
    match name.as_str() {
        "x264enc" | "x265enc" => {
            encoder.set_property("bitrate", kbps);
            if name == "x264enc" {
                encoder.set_property_from_str("speed-preset", "faster");
            }
        }
        "svtav1enc" | "av1enc" => encoder.set_property("target-bitrate", kbps),
        "openh264enc" => encoder.set_property("bitrate", kbps * 1000),
        _ if hardware => encoder.set_property("bitrate", kbps),
        _ => {}
    }
    Ok((encoder, hardware))
}

pub(super) fn parser(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "h264parse",
        Codec::Hevc => "h265parse",
        Codec::Av1 => "av1parse",
    }
}

pub(super) fn discard(pipeline: &gst::Pipeline, pad: &gst::Pad) {
    let Ok(sink) = gst::ElementFactory::make("fakesink").property("sync", false).property("async", false).build()
    else {
        return;
    };
    if pipeline.add(&sink).is_ok() {
        let _ = sink.sync_state_with_parent();
        if let Some(input) = sink.static_pad("sink") {
            let _ = pad.link(&input);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum PadKind {
    Video,
    Audio,
    Other,
}

pub(super) fn pad_kind(pad: &gst::Pad) -> PadKind {
    if let Some(kind) = pad.stream().map(|stream| stream.stream_type()) {
        if kind.contains(gst::StreamType::VIDEO) {
            return PadKind::Video;
        }
        if kind.contains(gst::StreamType::AUDIO) {
            return PadKind::Audio;
        }
        if !kind.is_empty() {
            return PadKind::Other;
        }
    }
    let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
    match caps.structure(0).map(|structure| structure.name().to_string()) {
        Some(name) if name.starts_with("video/") => PadKind::Video,
        Some(name) if name.starts_with("audio/") => PadKind::Audio,
        _ => PadKind::Other,
    }
}

pub(super) fn preroll(pipeline: &gst::Pipeline, linked: &AtomicUsize, expect: usize) -> Result<(), String> {
    if expect == 0 {
        return Ok(());
    }
    let bus = pipeline.bus().ok_or("no bus")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let (mut seen, mut ready) = (usize::MAX, false);
    loop {
        let now = linked.load(Ordering::SeqCst);
        if now != seen {
            seen = now;
            ready = false;
        }
        if now >= expect && ready {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return if now > 0 && now >= expect.min(1) { Ok(()) } else { Err("the source did not open".into()) };
        }
        let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(50)) else { continue };
        match message.view() {
            gst::MessageView::AsyncDone(_) => ready = linked.load(Ordering::SeqCst) == seen && seen > 0,
            gst::MessageView::Error(err) => return Err(format!("{} ({:?})", err.error(), err.debug())),
            _ => {}
        }
    }
}

pub(super) fn failure(pipeline: &gst::Pipeline) -> Result<(), String> {
    match pipeline.bus().and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error])) {
        Some(message) => match message.view() {
            gst::MessageView::Error(err) => Err(format!("{} ({:?})", err.error(), err.debug())),
            _ => Ok(()),
        },
        None => Ok(()),
    }
}

pub(super) fn wait_eos(
    pipeline: &gst::Pipeline, output: Option<&gst::Pipeline>, cancel: &AtomicBool, mut tick: impl FnMut(),
) -> Result<(), String> {
    let bus = pipeline.bus().ok_or("no bus")?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        tick();
        output.map_or(Ok(()), failure)?;
        let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else { continue };
        match message.view() {
            gst::MessageView::Eos(_) => return Ok(()),
            gst::MessageView::Error(err) => return Err(format!("{} ({:?})", err.error(), err.debug())),
            _ => {}
        }
    }
}

pub(super) struct Halt<'a>(pub(super) &'a gst::Pipeline);

impl Drop for Halt<'_> {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}
