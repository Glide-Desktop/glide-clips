use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::time::Duration;

use futures_channel::mpsc::UnboundedSender;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSrc};

use super::elements::{
    Halt, PadKind, discard, failure, first_of, make, pad_kind, parser, preroll, video_encoder, wait_eos,
};
use super::{AUDIO_KBPS, Job, Progress, Quality, Segment, Transform, target_size};

struct Encoder {
    pub(super) pipeline: gst::Pipeline,
    pub(super) video: Option<AppSrc>,
    pub(super) audio: AppSrc,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

fn encoder(
    job: &Job, size: Option<(u32, u32)>, fps: gst::Fraction, sender: &UnboundedSender<Progress>,
) -> Result<Encoder, String> {
    let pipeline = gst::Pipeline::new();
    let mux = make("mp4mux")?;
    let sink = gst::ElementFactory::make("filesink")
        .property("location", job.output.to_string_lossy().as_ref())
        .build()
        .map_err(|err| err.to_string())?;
    pipeline.add_many([&mux, &sink]).map_err(|err| err.to_string())?;
    mux.link(&sink).map_err(|err| err.to_string())?;
    let video = match size {
        Some((width, height)) => {
            let caps = gst::Caps::builder("video/x-raw")
                .field("format", "I420")
                .field("width", width as i32)
                .field("height", height as i32)
                .field("framerate", fps)
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .build();
            let source =
                AppSrc::builder().caps(&caps).format(gst::Format::Time).block(true).max_bytes(64 << 20).build();
            let convert = make("videoconvert")?;
            let (encode, hardware) = video_encoder(job.codec, job.quality.video_bitrate(job.codec))?;
            let _ = sender.unbounded_send(Progress::Hardware(hardware));
            let parse = make(parser(job.codec))?;
            pipeline.add_many([source.upcast_ref(), &convert, &encode, &parse]).map_err(|err| err.to_string())?;
            gst::Element::link_many([source.upcast_ref(), &convert, &encode, &parse]).map_err(|err| err.to_string())?;
            parse.link(&mux).map_err(|err| err.to_string())?;
            Some(source)
        }
        None => None,
    };
    let caps = gst::Caps::builder("audio/x-raw")
        .field("format", "S16LE")
        .field("layout", "interleaved")
        .field("rate", 48_000)
        .field("channels", 2)
        .build();
    let audio = AppSrc::builder().caps(&caps).format(gst::Format::Time).block(true).max_bytes(16 << 20).build();
    let convert = make("audioconvert")?;
    let aac = first_of(&["fdkaacenc", "avenc_aac"])?;
    if aac.has_property("bitrate") {
        aac.set_property("bitrate", (AUDIO_KBPS * 1000) as i32);
    }
    let parse = make("aacparse")?;
    pipeline.add_many([audio.upcast_ref(), &convert, &aac, &parse]).map_err(|err| err.to_string())?;
    gst::Element::link_many([audio.upcast_ref(), &convert, &aac, &parse]).map_err(|err| err.to_string())?;
    parse.link(&mux).map_err(|err| err.to_string())?;
    let encoder = Encoder { pipeline, video, audio };
    encoder.pipeline.set_state(gst::State::Playing).map_err(|err| err.to_string())?;
    Ok(encoder)
}

fn probe(uri: &str) -> Option<(u32, u32, gst::Fraction, bool)> {
    let info = crate::info::discover(uri, Duration::from_secs(10)).ok()?;
    let has_audio = !info.audio.is_empty();
    let video = info.video?;
    let fps = if video.fps > 0.0 {
        gst::Fraction::approximate_f64(video.fps).unwrap_or(gst::Fraction::new(25, 1))
    } else {
        gst::Fraction::new(25, 1)
    };
    Some((video.width, video.height, fps, has_audio))
}

fn retime(sample: &gst::Sample, offset: gst::ClockTime) -> Option<gst::Buffer> {
    let buffer = sample.buffer()?;
    let segment = sample.segment()?.downcast_ref::<gst::ClockTime>()?;
    let pts = buffer.pts()?;
    let running = segment.to_running_time(pts)?;
    let mut copy = buffer.copy();
    let writable = copy.make_mut();
    writable.set_pts(running + offset);
    writable.set_dts(gst::ClockTime::NONE);
    Some(copy)
}

fn silence(audio: &AppSrc, mut at: gst::ClockTime, end: gst::ClockTime) {
    while at < end {
        let span = gst::ClockTime::from_mseconds(100).min(end - at);
        let frames = span.nseconds() * 48_000 / 1_000_000_000;
        if frames == 0 {
            return;
        }
        let Ok(mut buffer) = gst::Buffer::with_size(frames as usize * 4) else { return };
        {
            let writable = buffer.get_mut().expect("fresh buffer");
            if let Ok(mut map) = writable.map_writable() {
                map.as_mut_slice().fill(0);
            }
            writable.set_pts(at);
            writable.set_duration(span);
        }
        if audio.push_buffer(buffer).is_err() {
            return;
        }
        at += span;
    }
}

pub(super) fn transcode(job: &Job, cancel: &AtomicBool, sender: &UnboundedSender<Progress>) -> Result<(), String> {
    crate::init()?;
    let first = job.segments.first().ok_or("nothing to export")?;
    let probed = probe(&first.uri);
    let size = match (job.quality, probed) {
        (Quality::AudioOnly, _) | (_, None) => None,
        (quality, Some((width, height, _, _))) => target_size(width, height, quality, first.transform.turn.sideways()),
    };
    let fps = probed.map_or(gst::Fraction::new(25, 1), |probed| probed.2);
    let encoder = encoder(job, size, fps, sender)?;
    let total: Duration = job.segments.iter().map(Segment::length).sum();
    let mut offset = gst::ClockTime::ZERO;
    for segment in &job.segments {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let streams = crate::info::discover(&segment.uri, Duration::from_secs(10)).map_err(|err| format!("{err:?}"))?;
        let expect = usize::from(size.is_some() && streams.video.is_some()) + usize::from(!streams.audio.is_empty());
        let pass = Pass { segment, encoder: &encoder, size, fps, offset, total, expect };
        decode_into(&pass, cancel, sender)?;
        offset += gst::ClockTime::from_nseconds(segment.length().as_nanos() as u64);
    }
    if let Some(video) = &encoder.video {
        let _ = video.end_of_stream();
    }
    let _ = encoder.audio.end_of_stream();
    wait_eos(&encoder.pipeline, None, cancel, || {})
}

fn video_chain((width, height): (u32, u32), fps: gst::Fraction, transform: Transform) -> Option<Vec<gst::Element>> {
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "I420")
        .field("width", width as i32)
        .field("height", height as i32)
        .field("framerate", fps)
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    [
        gst::ElementFactory::make("videoconvert").build(),
        gst::ElementFactory::make("videoflip").property_from_str("method", transform.method()).build(),
        gst::ElementFactory::make("videoscale").property("add-borders", true).build(),
        gst::ElementFactory::make("videorate").build(),
        gst::ElementFactory::make("videoconvert").build(),
        gst::ElementFactory::make("capsfilter").property("caps", &caps).build(),
    ]
    .into_iter()
    .map(Result::ok)
    .collect()
}

fn audio_chain() -> Option<Vec<gst::Element>> {
    let caps = gst::Caps::builder("audio/x-raw")
        .field("format", "S16LE")
        .field("layout", "interleaved")
        .field("rate", 48_000)
        .field("channels", 2)
        .build();
    [
        gst::ElementFactory::make("audioconvert").build(),
        gst::ElementFactory::make("audioresample").build(),
        gst::ElementFactory::make("capsfilter").property("caps", &caps).build(),
    ]
    .into_iter()
    .map(Result::ok)
    .collect()
}

fn pushing(
    target: AppSrc, offset: gst::ClockTime, silence_until: Option<gst::ClockTime>, started: Arc<AtomicBool>,
) -> gstreamer_app::AppSinkCallbacks {
    let reached = Arc::new(AtomicU64::new(offset.nseconds()));
    let (last, filled) = (reached.clone(), target.clone());
    gstreamer_app::AppSinkCallbacks::builder()
        .eos(move |_| {
            if let Some(end) = silence_until.filter(|_| started.load(Ordering::SeqCst)) {
                let from = last.fetch_max(end.nseconds(), Ordering::Relaxed);
                silence(&filled, gst::ClockTime::from_nseconds(from), end);
            }
        })
        .new_sample(move |sink| {
            let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
            if let Some(buffer) = retime(&sample, offset) {
                let end =
                    buffer.pts().map_or(0, |pts| (pts + buffer.duration().unwrap_or(gst::ClockTime::ZERO)).nseconds());
                reached.fetch_max(end, Ordering::Relaxed);
                target.push_buffer(buffer).map_err(|_| gst::FlowError::Flushing)?;
            }
            Ok(gst::FlowSuccess::Ok)
        })
        .build()
}

#[derive(Clone, Copy)]
struct Pass<'a> {
    pub(super) segment: &'a Segment,
    pub(super) encoder: &'a Encoder,
    size: Option<(u32, u32)>,
    fps: gst::Fraction,
    pub(super) offset: gst::ClockTime,
    pub(super) total: Duration,
    pub(super) expect: usize,
}

fn decode_into(pass: &Pass<'_>, cancel: &AtomicBool, sender: &UnboundedSender<Progress>) -> Result<(), String> {
    let Pass { segment, encoder, size, fps, offset, total, expect } = *pass;
    let pipeline = gst::Pipeline::new();
    let source = gst::ElementFactory::make("uridecodebin3")
        .property("uri", &segment.uri)
        .build()
        .map_err(|err| err.to_string())?;
    pipeline.add(&source).map_err(|err| err.to_string())?;
    let audio_seen = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let linked = Arc::new(AtomicUsize::new(0));
    let video_target = encoder.video.clone();
    let audio_target = encoder.audio.clone();
    let transform = segment.transform;
    let length = segment.length();
    let until = offset + gst::ClockTime::from_nseconds(length.as_nanos() as u64);
    let weak = pipeline.downgrade();
    let seen = audio_seen.clone();
    let running = started.clone();
    let counter = linked.clone();
    source.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let sink = AppSink::builder().sync(false).build();
        let kind = pad_kind(pad);
        let picked = match kind {
            PadKind::Video => size
                .zip(video_target.clone())
                .and_then(|(size, target)| video_chain(size, fps, transform).map(|chain| (chain, target))),
            PadKind::Audio => audio_chain().map(|chain| (chain, audio_target.clone())),
            PadKind::Other => None,
        };
        let Some((chain, target)) = picked else {
            discard(&pipeline, pad);
            return;
        };
        sink.set_callbacks(pushing(target, offset, (kind == PadKind::Audio).then_some(until), running.clone()));
        let mut all: Vec<&gst::Element> = chain.iter().collect();
        all.push(sink.upcast_ref());
        if pipeline.add_many(all.iter().copied()).is_err() || gst::Element::link_many(all.iter().copied()).is_err() {
            return;
        }
        for element in &all {
            let _ = element.sync_state_with_parent();
        }
        if let Some(input) = chain.first().and_then(|first| first.static_pad("sink"))
            && pad.link(&input).is_ok()
        {
            if kind == PadKind::Audio {
                seen.store(true, Ordering::SeqCst);
            }
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let _halt = Halt(&pipeline);
    pipeline.set_state(gst::State::Paused).map_err(|err| err.to_string())?;
    preroll(&pipeline, &linked, expect)?;
    let start = gst::ClockTime::from_nseconds(segment.start.as_nanos() as u64);
    let end = gst::ClockTime::from_nseconds(segment.end.as_nanos() as u64);
    started.store(true, Ordering::SeqCst);
    pipeline
        .seek(1.0, gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, gst::SeekType::Set, start, gst::SeekType::Set, end)
        .map_err(|err| err.to_string())?;
    let _ = pipeline.state(gst::ClockTime::from_seconds(10));
    pipeline.set_state(gst::State::Playing).map_err(|err| err.to_string())?;
    let done_before = Duration::from_nanos(offset.nseconds());
    let tick = || {
        let at = pipeline
            .query_position::<gst::ClockTime>()
            .map_or(Duration::ZERO, |at| Duration::from_nanos(at.nseconds()).saturating_sub(segment.start).min(length));
        let fraction = (done_before + at).as_secs_f64() / total.as_secs_f64().max(0.001);
        let _ = sender.unbounded_send(Progress::Fraction(fraction.clamp(0.0, 1.0)));
    };
    let silent = !audio_seen.load(Ordering::SeqCst);
    let outcome = std::thread::scope(|scope| {
        let filler = silent.then(|| scope.spawn(|| silence(&encoder.audio, offset, until)));
        let mut outcome = wait_eos(&pipeline, Some(&encoder.pipeline), cancel, tick);
        while outcome.is_ok()
            && !cancel.load(Ordering::Relaxed)
            && filler.as_ref().is_some_and(|filler| !filler.is_finished())
        {
            std::thread::sleep(Duration::from_millis(20));
            outcome = failure(&encoder.pipeline);
        }
        if outcome.is_err() || cancel.load(Ordering::Relaxed) {
            let _ = encoder.pipeline.set_state(gst::State::Null);
        }
        outcome
    });
    let _ = pipeline.set_state(gst::State::Null);
    outcome
}
