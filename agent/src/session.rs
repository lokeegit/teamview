//! One remote-control session: a WebRTC peer connection to one controller.
//!
//! Security: nothing is streamed and no input is accepted until the controller proves it
//! knows the access password. The password travels only inside the DTLS-encrypted data
//! channel, so the signaling server never sees it.

use crate::config::Config;
use crate::auth;
use crate::input::{self, Cmd};
use crate::stream::{self, EncodedFrame, StreamHandle};
use anyhow::{Result, anyhow};
use log::{info, warn};
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_H264;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit};
use webrtc::media_stream::Track;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent,
    RTCPeerConnectionState, RTCSessionDescription, Registry, register_default_interceptors,
};

/// State shared by all sessions of this agent.
pub struct Shared {
    pub config: Mutex<Config>,
    /// (consecutive failures, locked until)
    pub auth_guard: Mutex<(u32, Option<Instant>)>,
    /// Last accepted TOTP time step (prevents replaying a code).
    pub last_totp_step: Mutex<u64>,
    /// The session currently streaming (only one viewer at a time in Phase 1).
    pub active: Mutex<Option<(String, Arc<StreamHandle>)>>,
}

#[derive(Deserialize)]
pub struct IceServerMsg {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

enum Ev {
    State(RTCPeerConnectionState),
    Ctl(String),
    CtlOpen,
    Mouse(String),
    ChannelClosed,
}

struct Handler {
    session_id: String,
    to_server: mpsc::UnboundedSender<String>,
    events: mpsc::UnboundedSender<Ev>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            let msg = json!({"type": "signal", "sessionId": self.session_id,
                             "data": {"kind": "ice", "candidate": init}});
            let _ = self.to_server.send(msg.to_string());
        }
    }
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.events.send(Ev::State(state));
    }
}

fn pump(dc: Arc<dyn DataChannel>, tx: mpsc::UnboundedSender<Ev>, wrap: fn(String) -> Ev, notify_open: bool) {
    tokio::spawn(async move {
        while let Some(ev) = dc.poll().await {
            match ev {
                DataChannelEvent::OnMessage(m) => {
                    if let Ok(s) = String::from_utf8(m.data.to_vec()) {
                        let _ = tx.send(wrap(s));
                    }
                }
                DataChannelEvent::OnOpen if notify_open => {
                    let _ = tx.send(Ev::CtlOpen);
                }
                DataChannelEvent::OnClose => break,
                _ => {}
            }
        }
        let _ = tx.send(Ev::ChannelClosed);
    });
}

pub async fn run(
    session_id: String,
    ice: Vec<IceServerMsg>,
    to_server: mpsc::UnboundedSender<String>,
    mut from_server: mpsc::UnboundedReceiver<Value>,
    shared: Arc<Shared>,
) -> Result<()> {
    let h264 = RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90000,
            channels: 0,
            sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".into(),
            rtcp_feedback: vec![],
        },
        payload_type: 102,
        ..Default::default()
    };
    let mut media_engine = MediaEngine::default();
    media_engine.register_codec(h264.clone(), RtpCodecKind::Video)?;
    let registry = register_default_interceptors(Registry::new(), &mut media_engine)?;

    let ice_servers = ice
        .into_iter()
        .map(|s| RTCIceServer {
            urls: s.urls,
            username: s.username.unwrap_or_default(),
            credential: s.credential.unwrap_or_default(),
            ..Default::default()
        })
        .collect();
    let config = RTCConfigurationBuilder::new().with_ice_servers(ice_servers).build();

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let handler = Arc::new(Handler {
        session_id: session_id.clone(),
        to_server: to_server.clone(),
        events: ev_tx.clone(),
    });
    let runtime = webrtc::runtime::default_runtime().ok_or_else(|| anyhow!("no webrtc runtime"))?;
    let pc = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_media_engine(media_engine)
        .with_interceptor_registry(registry)
        .with_handler(handler)
        .with_runtime(runtime)
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await?;

    let ssrc: u32 = {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).map_err(|e| anyhow!("rng: {e}"))?;
        u32::from_le_bytes(b)
    };
    let track = Arc::new(TrackLocalStaticSample::new(
        Instant::now(),
        MediaStreamTrack::new(
            "remotedesk".into(),
            "screen".into(),
            "screen".into(),
            RtpCodecKind::Video,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                codec: h264.rtp_codec.clone(),
                ..Default::default()
            }],
        ),
    )?);
    let sender = pc.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await?;

    let ctl = pc.create_data_channel("ctl", None).await?;
    let mouse = pc
        .create_data_channel(
            "mouse",
            Some(RTCDataChannelInit { ordered: false, max_retransmits: Some(0), ..Default::default() }),
        )
        .await?;
    pump(ctl.clone(), ev_tx.clone(), Ev::Ctl, true);
    pump(mouse.clone(), ev_tx.clone(), Ev::Mouse, false);

    let offer = pc.create_offer(None).await?;
    pc.set_local_description(offer.clone()).await?;
    let _ = to_server.send(
        json!({"type": "signal", "sessionId": session_id, "data": {"kind": "offer", "sdp": offer}}).to_string(),
    );

    let nonce = crate::config::random_bytes::<32>();
    let mut have_remote = false;
    let mut pending_ice: Vec<RTCIceCandidateInit> = vec![];
    let mut authed: Option<Arc<StreamHandle>> = None;
    // Abort if the controller never authenticates.
    let deadline = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(deadline);

    let result: Result<()> = loop {
        tokio::select! {
            _ = &mut deadline, if authed.is_none() => break Err(anyhow!("authentication timeout")),
            msg = from_server.recv() => {
                let Some(msg) = msg else { break Ok(()) };
                match msg.get("kind").and_then(Value::as_str) {
                    Some("answer") => {
                        let desc: RTCSessionDescription = serde_json::from_value(msg["sdp"].clone())?;
                        pc.set_remote_description(desc).await?;
                        have_remote = true;
                        for c in pending_ice.drain(..) {
                            if let Err(e) = pc.add_ice_candidate(c).await { warn!("ice: {e}"); }
                        }
                    }
                    Some("ice") => {
                        if let Ok(c) = serde_json::from_value::<RTCIceCandidateInit>(msg["candidate"].clone()) {
                            if c.candidate.is_empty() { continue; }
                            if have_remote {
                                if let Err(e) = pc.add_ice_candidate(c).await { warn!("ice: {e}"); }
                            } else {
                                pending_ice.push(c);
                            }
                        }
                    }
                    Some("bye") => break Ok(()),
                    _ => {}
                }
            }
            ev = ev_rx.recv() => {
                let Some(ev) = ev else { break Ok(()) };
                match ev {
                    Ev::State(s) => {
                        info!("session {session_id}: {s}");
                        if matches!(s, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) {
                            break Ok(());
                        }
                    }
                    Ev::ChannelClosed => break Ok(()),
                    Ev::CtlOpen => {
                        let hello = auth::hello(&shared.config.lock().unwrap(), &nonce);
                        let _ = ctl.send_text(&hello.to_string()).await;
                    }
                    Ev::Ctl(text) => {
                        let Ok(m) = serde_json::from_str::<Value>(&text) else { continue };
                        if authed.is_none() {
                            if m["t"] == "auth" {
                                let proof = m["proof"].as_str().unwrap_or_default().to_owned();
                                let host_fp = pc.local_description().await.and_then(|d| auth::sdp_fingerprint(&d.sdp));
                                let client_fp = pc.remote_description().await.and_then(|d| auth::sdp_fingerprint(&d.sdp));
                                log::debug!("auth fps host={host_fp:?} client={client_fp:?}");
                                let (Some(host_fp), Some(client_fp)) = (host_fp, client_fp) else { continue };
                                match authenticate(&shared, nonce, host_fp, client_fp, proof).await {
                                    Ok(()) => {
                                        let handle = start_streaming(&shared, &session_id, &track, &sender).await?;
                                        // Wait briefly for the first capture so we can report the size.
                                        let mut mon = handle.monitor();
                                        for _ in 0..20 {
                                            if mon.is_some() { break; }
                                            tokio::time::sleep(Duration::from_millis(50)).await;
                                            mon = handle.monitor();
                                        }
                                        let (w, h) = mon.map(|m| (m.width, m.height)).unwrap_or((0, 0));
                                        let device_id = shared.config.lock().unwrap().device_id.clone();
                                        let _ = ctl.send_text(&json!({"t": "auth-ok", "w": w, "h": h,
                                            "deviceId": device_id}).to_string()).await;
                                        info!("session {session_id}: authenticated, streaming");
                                        authed = Some(handle);
                                    }
                                    Err(retry_in) => {
                                        let _ = ctl.send_text(&json!({"t": "auth-fail", "retryIn": retry_in}).to_string()).await;
                                    }
                                }
                            }
                            continue;
                        }
                        let handle = authed.as_ref().unwrap();
                        let Some(mon) = handle.monitor() else { continue };
                        let num = |k: &str| m[k].as_f64().unwrap_or(0.0);
                        match m["t"].as_str().unwrap_or("") {
                            "btn" => input::inject(mon, Cmd::Button(num("x"), num("y"), num("b") as u8, m["down"] == true)),
                            "wheel" => input::inject(mon, Cmd::Wheel(num("dx") as i32, num("dy") as i32)),
                            "key" => input::inject(mon, Cmd::Key(num("sc") as u16, m["ext"] == true, m["down"] == true)),
                            "text" => input::inject(mon, Cmd::Text(m["s"].as_str().unwrap_or("").to_owned())),
                            "cad" => input::inject(mon, Cmd::CtrlAltDel),
                            "keyframe" => handle.request_keyframe(),
                            "ping" => { let _ = ctl.send_text(&json!({"t": "pong", "ts": m["ts"]}).to_string()).await; }
                            _ => {}
                        }
                    }
                    Ev::Mouse(text) => {
                        let (Some(handle), Ok(m)) = (authed.as_ref(), serde_json::from_str::<Value>(&text)) else { continue };
                        if let (Some(mon), Some(x), Some(y)) = (handle.monitor(), m["x"].as_f64(), m["y"].as_f64()) {
                            input::inject(mon, Cmd::Move(x, y));
                        }
                    }
                }
            }
        }
    };

    // Stop streaming if we were the active session.
    if let Some(h) = &authed {
        h.stop();
    }
    {
        let mut active = shared.active.lock().unwrap();
        if active.as_ref().is_some_and(|(id, _)| id == &session_id) {
            *active = None;
        }
    }
    let _ = to_server.send(json!({"type": "bye", "sessionId": session_id}).to_string());
    let _ = pc.close().await;
    info!("session {session_id} closed");
    result
}

/// Ok(()) on success, Err(seconds until next attempt allowed) on failure.
async fn authenticate(
    shared: &Arc<Shared>,
    nonce: [u8; 32],
    host_fp: String,
    client_fp: String,
    proof: String,
) -> std::result::Result<(), u64> {
    {
        let g = shared.auth_guard.lock().unwrap();
        if let Some(until) = g.1 {
            let now = Instant::now();
            if until > now {
                return Err((until - now).as_secs() + 1);
            }
        }
    }
    let cfg = shared.config.lock().unwrap().clone();
    let last = *shared.last_totp_step.lock().unwrap();
    let step = auth::verify(&cfg, &nonce, &host_fp, &client_fp, &proof, last);
    let mut g = shared.auth_guard.lock().unwrap();
    if let Some(step) = step {
        *g = (0, None);
        if cfg.totp_secret.is_some() {
            *shared.last_totp_step.lock().unwrap() = step;
        }
        Ok(())
    } else {
        g.0 += 1;
        warn!("failed authentication attempt #{}", g.0);
        // Exponential lockout from the 3rd failure: 30s, 60s, 120s ... max 1h.
        if g.0 >= 3 {
            let secs = (30u64 << (g.0 - 3).min(7)).min(3600);
            g.1 = Some(Instant::now() + Duration::from_secs(secs));
            return Err(secs);
        }
        Err(0)
    }
}

async fn start_streaming(
    shared: &Arc<Shared>,
    session_id: &str,
    track: &Arc<TrackLocalStaticSample>,
    sender: &Arc<dyn webrtc::rtp_transceiver::RtpSender>,
) -> Result<Arc<StreamHandle>> {
    let payload_type = sender
        .get_parameters()
        .await?
        .rtp_parameters
        .codecs
        .first()
        .map(|c| c.payload_type)
        .ok_or_else(|| anyhow!("no negotiated video codec"))?;
    let ssrc = *track.ssrcs().await.first().ok_or_else(|| anyhow!("track has no ssrc"))?;

    let (tx, mut rx) = mpsc::channel::<EncodedFrame>(8);
    let cfg = shared.config.lock().unwrap().clone();
    let handle = Arc::new(stream::start(&cfg, tx));
    // Replacing the previous handle drops it, which stops the previous session's capture.
    if let Some((_, old)) = shared.active.lock().unwrap().replace((session_id.to_owned(), handle.clone())) {
        old.stop();
    }

    let track = track.clone();
    tokio::spawn(async move {
        while let Some(f) = rx.recv().await {
            let sample = Sample { data: f.data, duration: f.duration, ..Sample::new(Instant::now()) };
            if let Err(e) = track.sample_writer(ssrc, payload_type).write_sample(&sample).await {
                warn!("write_sample: {e}");
                break;
            }
        }
    });
    Ok(handle)
}
