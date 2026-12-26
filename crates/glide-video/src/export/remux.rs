use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

use futures_channel::mpsc::UnboundedSender;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSrc};

use super::elements::{Halt, discard, make, preroll, wait_eos};
use super::{Job, Progress, Segment, Turn, container_of};

const PASSTHROUGH: &str = "video/x-h264; video/x-h265; video/x-av1; video/x-vp9; video/x-vp8; video/mpeg; \
                           audio/mpeg; audio/x-opus; audio/x-vorbis; audio/x-flac; audio/x-ac3; audio/x-eac3; \
                           audio/x-alac; audio/x-raw";

fn passthrough() -> gst::Caps {
    PASSTHROUGH.parse().unwrap_or_else(|_| gst::Caps::new_any())
}

pub(super) fn remux(job: &Job, cancel: &AtomicBool, sender: &UnboundedSender<Progress>) -> Result<(), String> {
    crate::init()?;
    let first = job.segments.first().ok_or("nothing to export")?;
    let container = container_of(&first.uri);
    let pipeline = gst::Pipeline::new();
    let mux = make(if container == "mkv" { "matroskamux" } else { "qtmux" })?;
    let sink = gst::ElementFactory::make("filesink")
        .property("location", job.output.to_string_lossy().as_ref())
        .build()
        .map_err(|err| err.to_string())?;
    pipeline.add_many([&mux, &sink]).map_err(|err| err.to_string())?;
    mux.link(&sink).map_err(|err| err.to_string())?;
    let _halt = Halt(&pipeline);
    let streams = streams_of(&first.uri)?;
    let mut sources = Vec::new();
    for caps in &streams {
        let source = AppSrc::builder().caps(caps).format(gst::Format::Time).block(true).max_bytes(32 << 20).build();
        pipeline.add(&source).map_err(|err| err.to_string())?;
        let pad = source.static_pad("src").ok_or("no src pad")?;
        let target = mux.compatible_pad(&pad, Some(caps)).ok_or_else(|| format!("the muxer refuses {caps}"))?;
        pad.link(&target).map_err(|err| format!("{err:?}"))?;
        sources.push(source);
    }
    pipeline.set_state(gst::State::Playing).map_err(|err| err.to_string())?;
    if first.transform.turn != Turn::None {
        let orientation = format!("rotate-{}", first.transform.turn.degrees());
        let mut tags = gst::TagList::new();
        tags.get_mut().unwrap().add::<gst::tags::ImageOrientation>(&orientation.as_str(), gst::TagMergeMode::Replace);
        for (_, source) in streams.iter().zip(&sources).filter(|(caps, _)| is_video(caps)) {
            if !source.send_event(gst::event::Tag::new(tags.clone())) {
                return Err("the muxer refuses the orientation".into());
            }
        }
    }
    let total: Duration = job.segments.iter().map(Segment::length).sum();
    let mut offset = gst::ClockTime::ZERO;
    for segment in &job.segments {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let took = copy_segment(segment, &streams, &sources, &pipeline, offset, total, cancel, sender)?;
        offset += took;
    }
    for source in &sources {
        let _ = source.end_of_stream();
    }
    wait_eos(&pipeline, None, cancel, || {})
}

fn is_video(caps: &gst::Caps) -> bool {
    caps.structure(0).is_some_and(|structure| structure.name().starts_with("video/"))
}

fn expect_av(uri: &str) -> usize {
    crate::info::discover(uri, Duration::from_secs(10))
        .map_or(1, |info| usize::from(info.video.is_some()) + usize::from(!info.audio.is_empty()))
}

fn streams_of(uri: &str) -> Result<Vec<gst::Caps>, String> {
    let pipeline = gst::Pipeline::new();
    let source = gst::ElementFactory::make("uridecodebin3")
        .property("uri", uri)
        .property("caps", passthrough())
        .build()
        .map_err(|err| err.to_string())?;
    pipeline.add(&source).map_err(|err| err.to_string())?;
    let found = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink_found = found.clone();
    let linked = Arc::new(AtomicUsize::new(0));
    let counter = linked.clone();
    let weak = pipeline.downgrade();
    source.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let wanted = caps
            .structure(0)
            .is_some_and(|structure| structure.name().starts_with("video/") || structure.name().starts_with("audio/"));
        if !wanted {
            discard(&pipeline, pad);
            return;
        }
        let sink = AppSink::builder().sync(false).max_buffers(1).build();
        let store = sink_found.clone();
        sink.set_callbacks(
            gstreamer_app::AppSinkCallbacks::builder()
                .new_preroll(move |sink| {
                    if let Ok(sample) = sink.pull_preroll()
                        && let Some(caps) = sample.caps()
                    {
                        store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(caps.to_owned());
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        if pipeline.add(&sink).is_err() {
            return;
        }
        let _ = sink.sync_state_with_parent();
        if let Some(input) = sink.static_pad("sink")
            && pad.link(&input).is_ok()
        {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    {
        let _halt = Halt(&pipeline);
        pipeline.set_state(gst::State::Paused).map_err(|err| err.to_string())?;
        preroll(&pipeline, &linked, expect_av(uri))?;
    }
    let mut caps = found.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    caps.sort_by_key(|caps| !is_video(caps));
    if caps.is_empty() { Err("no streams to copy".into()) } else { Ok(caps) }
}

type Shared<T> = Arc<std::sync::Mutex<T>>;

fn copying(
    target: AppSrc, first: Shared<Option<gst::ClockTime>>, end: Shared<gst::ClockTime>, offset: gst::ClockTime,
) -> gstreamer_app::AppSinkCallbacks {
    gstreamer_app::AppSinkCallbacks::builder()
        .new_sample(move |sink| {
            let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
            let Some(buffer) = sample.buffer() else { return Ok(gst::FlowSuccess::Ok) };
            let Some(segment) = sample.segment().and_then(|segment| segment.downcast_ref::<gst::ClockTime>().cloned())
            else {
                return Ok(gst::FlowSuccess::Ok);
            };
            let running = |time: Option<gst::ClockTime>| {
                time.and_then(|time| segment.to_running_time_full(time)).and_then(gst::Signed::positive)
            };
            let Some(pts) = running(buffer.pts().or(buffer.dts())) else { return Ok(gst::FlowSuccess::Ok) };
            let base = *first.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(pts);
            let mut copy = buffer.copy();
            let writable = copy.make_mut();
            writable.set_pts(offset + pts.saturating_sub(base));
            writable.set_dts(running(buffer.dts()).map(|dts| offset + dts.saturating_sub(base)));
            let stop = offset + pts.saturating_sub(base) + buffer.duration().unwrap_or(gst::ClockTime::ZERO);
            {
                let mut last = end.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *last = (*last).max(stop);
            }
            target.push_buffer(copy).map_err(|_| gst::FlowError::Flushing)?;
            Ok(gst::FlowSuccess::Ok)
        })
        .build()
}

#[allow(clippy::too_many_arguments)] // One pass of the copy: the source segment, the open muxer and the job's controls
fn copy_segment(
    segment: &Segment, streams: &[gst::Caps], sources: &[AppSrc], output: &gst::Pipeline, offset: gst::ClockTime,
    total: Duration, cancel: &AtomicBool, sender: &UnboundedSender<Progress>,
) -> Result<gst::ClockTime, String> {
    let pipeline = gst::Pipeline::new();
    let source = gst::ElementFactory::make("uridecodebin3")
        .property("uri", &segment.uri)
        .property("caps", passthrough())
        .build()
        .map_err(|err| err.to_string())?;
    pipeline.add(&source).map_err(|err| err.to_string())?;
    let first_pts: Arc<std::sync::Mutex<Option<gst::ClockTime>>> = Arc::new(std::sync::Mutex::new(None));
    let last_end: Arc<std::sync::Mutex<gst::ClockTime>> = Arc::new(std::sync::Mutex::new(gst::ClockTime::ZERO));
    let weak = pipeline.downgrade();
    let expect = streams.len();
    let streams = streams.to_vec();
    let targets = sources.to_vec();
    let (first_shared, end_shared) = (first_pts.clone(), last_end.clone());
    let linked = Arc::new(AtomicUsize::new(0));
    let counter = linked.clone();
    source.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let Some(name) = caps.structure(0).map(|structure| structure.name().to_string()) else { return };
        let Some(index) = streams
            .iter()
            .position(|known| known.structure(0).is_some_and(|structure| structure.name() == name.as_str()))
        else {
            discard(&pipeline, pad);
            return;
        };
        let sink = AppSink::builder().sync(false).build();
        sink.set_callbacks(copying(targets[index].clone(), first_shared.clone(), end_shared.clone(), offset));
        if pipeline.add(&sink).is_err() {
            return;
        }
        let _ = sink.sync_state_with_parent();
        if let Some(input) = sink.static_pad("sink")
            && pad.link(&input).is_ok()
        {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let _halt = Halt(&pipeline);
    pipeline.set_state(gst::State::Paused).map_err(|err| err.to_string())?;
    preroll(&pipeline, &linked, expect)?;
    let start = gst::ClockTime::from_nseconds(segment.start.as_nanos() as u64);
    let end = gst::ClockTime::from_nseconds(segment.end.as_nanos() as u64);
    pipeline
        .seek(
            1.0,
            gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE,
            gst::SeekType::Set,
            start,
            gst::SeekType::Set,
            end,
        )
        .map_err(|err| err.to_string())?;
    let _ = pipeline.state(gst::ClockTime::from_seconds(10));
    *first_pts.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    pipeline.set_state(gst::State::Playing).map_err(|err| err.to_string())?;
    let done_before = Duration::from_nanos(offset.nseconds());
    let length = segment.length();
    let outcome = wait_eos(&pipeline, Some(output), cancel, || {
        let at = pipeline
            .query_position::<gst::ClockTime>()
            .map_or(Duration::ZERO, |at| Duration::from_nanos(at.nseconds()).saturating_sub(segment.start).min(length));
        let fraction = (done_before + at).as_secs_f64() / total.as_secs_f64().max(0.001);
        let _ = sender.unbounded_send(Progress::Fraction(fraction.clamp(0.0, 1.0)));
    });
    if outcome.is_err() || cancel.load(Ordering::Relaxed) {
        let _ = output.set_state(gst::State::Null);
    }
    let _ = pipeline.set_state(gst::State::Null);
    outcome?;
    let took = (*last_end.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).saturating_sub(offset);
    Ok(took)
}
