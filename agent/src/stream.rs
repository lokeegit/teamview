//! Capture + encode loop on a dedicated OS thread. Produces H.264 Annex-B access units.

use crate::capture::{Capturer, I420Frame, MonitorRect, scaled_dims};
use crate::config::Config;
use bytes::Bytes;
use log::{info, warn};
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, RateControlMode, UsageType,
};
use openh264::formats::YUVSlices;
use openh264::OpenH264API;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub struct EncodedFrame {
    pub data: Bytes,
    pub duration: Duration,
}

pub struct StreamHandle {
    stop: Arc<AtomicBool>,
    pub keyframe: Arc<AtomicBool>,
    pub monitor: Arc<Mutex<Option<MonitorRect>>>,
}

impl StreamHandle {
    pub fn request_keyframe(&self) {
        self.keyframe.store(true, Ordering::Relaxed);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn monitor(&self) -> Option<MonitorRect> {
        *self.monitor.lock().unwrap()
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

const KEYFRAME_INTERVAL: Duration = Duration::from_secs(4);

pub fn start(cfg: &Config, tx: mpsc::Sender<EncodedFrame>) -> StreamHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let keyframe = Arc::new(AtomicBool::new(true));
    let monitor = Arc::new(Mutex::new(None));
    let (s, k, m) = (stop.clone(), keyframe.clone(), monitor.clone());
    let (max_w, max_h, fps, kbps) = (cfg.max_width, cfg.max_height, cfg.fps.clamp(1, 60), cfg.bitrate_kbps);
    std::thread::Builder::new()
        .name("capture".into())
        .spawn(move || {
            if let Err(e) = run(s, k, m, tx, max_w, max_h, fps, kbps) {
                warn!("capture thread ended: {e:#}");
            }
        })
        .expect("spawn capture thread");
    StreamHandle { stop, keyframe, monitor }
}

#[allow(clippy::too_many_arguments)]
fn run(
    stop: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
    monitor: Arc<Mutex<Option<MonitorRect>>>,
    tx: mpsc::Sender<EncodedFrame>,
    max_w: usize,
    max_h: usize,
    fps: u32,
    kbps: u32,
) -> anyhow::Result<()> {
    let interval = Duration::from_micros(1_000_000 / fps as u64);
    let mut cap: Option<Capturer> = None;
    let mut enc: Option<(Encoder, I420Frame)> = None;
    let mut have_frame = false;
    let mut last_key = Instant::now();
    let mut last_sent = Instant::now();
    let mut last_warn: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) && !tx.is_closed() {
        let tick = Instant::now();

        // (Re)create the duplicator: needed at start and after mode changes / desktop switches.
        if cap.is_none() {
            let desk = crate::desktop::follow_input_desktop();
            match Capturer::new() {
                Ok(c) => {
                    let mon = c.monitor;
                    info!("capturing {}x{} at ({}, {}) on desktop {:?}", mon.width, mon.height, mon.left, mon.top, desk);
                    last_warn = None;
                    let (w, h) = scaled_dims(mon.width as usize, mon.height as usize, max_w, max_h);
                    let same = enc.as_ref().is_some_and(|(_, f)| f.width == w && f.height == h);
                    if !same {
                        let config = EncoderConfig::new()
                            .usage_type(UsageType::ScreenContentRealTime)
                            .rate_control_mode(RateControlMode::Bitrate)
                            .bitrate(BitRate::from_bps(kbps * 1000))
                            .max_frame_rate(FrameRate::from_hz(fps as f32))
                            .adaptive_quantization(false)
                            .background_detection(false)
                            .skip_frames(true);
                        let e = Encoder::with_api_config(OpenH264API::from_source(), config)?;
                        info!("encoding {w}x{h} @ {fps} fps, {kbps} kbps");
                        enc = Some((e, I420Frame::new(w, h)));
                        have_frame = false;
                    }
                    *monitor.lock().unwrap() = Some(mon);
                    keyframe.store(true, Ordering::Relaxed);
                    cap = Some(c);
                }
                Err(e) => {
                    // Typical while the secure desktop is shown and we aren't SYSTEM. Log sparingly.
                    if last_warn.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                        warn!("screen capture unavailable on desktop {desk:?} ({e:#}); retrying");
                        last_warn = Some(Instant::now());
                    }
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
        }

        let (encoder, frame) = enc.as_mut().unwrap();
        let changed = match cap.as_mut().unwrap().next_frame(interval.as_millis() as u32, frame) {
            Ok(c) => c,
            Err(e) => {
                info!("capture reset: {e:#}");
                cap = None;
                continue;
            }
        };
        have_frame |= changed;
        if !have_frame {
            continue;
        }

        let want_key = keyframe.swap(false, Ordering::Relaxed) || last_key.elapsed() >= KEYFRAME_INTERVAL;
        if !changed && !want_key {
            continue;
        }
        if want_key {
            encoder.force_intra_frame();
            last_key = Instant::now();
        }
        let yuv = YUVSlices::new(
            (&frame.y, &frame.u, &frame.v),
            (frame.width, frame.height),
            (frame.width, frame.width / 2, frame.width / 2),
        );
        let bitstream = encoder.encode(&yuv)?;
        let data = bitstream.to_vec();
        if !data.is_empty() {
            let now = Instant::now();
            let duration = now - last_sent;
            last_sent = now;
            match tx.try_send(EncodedFrame { data: Bytes::from(data), duration }) {
                Ok(()) => {}
                // Network can't keep up: drop this frame and resync with a keyframe.
                Err(mpsc::error::TrySendError::Full(_)) => keyframe.store(true, Ordering::Relaxed),
                Err(mpsc::error::TrySendError::Closed(_)) => break,
            }
        }

        // Cap the frame rate.
        let spent = tick.elapsed();
        if spent < interval {
            std::thread::sleep(interval - spent);
        }
    }
    Ok(())
}
