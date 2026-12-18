//! RemoteDesk host agent.
//!
//! Usage (commands that change the installed config need an Administrator terminal):
//!   remotedesk-agent install                 install/upgrade the Windows service (auto-start)
//!   remotedesk-agent uninstall               remove the service
//!   remotedesk-agent set-password            set the access password
//!   remotedesk-agent enable-2fa              require a 6-digit authenticator code too
//!   remotedesk-agent disable-2fa
//!   remotedesk-agent set-server <ws-url>     e.g. wss://remote.example.com/ws
//!   remotedesk-agent info                    show device ID, server, config path
//!   remotedesk-agent [run]                   run in this console (no lock-screen support)
//!   (internal) service | helper

mod auth;
mod capture;
mod config;
mod desktop;
mod input;
mod service;
mod session;
mod stream;

use anyhow::{Result, bail};
use config::Config;
use futures_util::{SinkExt, StreamExt};
use log::{error, info, warn};
use serde_json::{Value, json};
use session::{IceServerMsg, Shared};
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

const LOG_FILTER: &str = "info,webrtc=warn,rtc=warn,rtc_dtls=error,rtc_mdns=error,rtc_ice=warn";

fn init_file_log(name: &str) {
    let dir = config::program_data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{name}.log"));
    if std::fs::metadata(&path).map(|m| m.len() > 5_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join(format!("{name}.old.log")));
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
    let mut b = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG_FILTER));
    if let Ok(f) = file {
        b.target(env_logger::Target::Pipe(Box::new(f)));
    }
    b.init();
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim_end_matches(['\r', '\n']).to_owned())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str);

    match cmd {
        Some("service") => {
            config::SYSTEM_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
            init_file_log("service");
            return service::dispatch();
        }
        Some("helper") => {
            config::SYSTEM_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
            init_file_log("helper");
        }
        _ => env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG_FILTER)).init(),
    }

    // Work in physical pixels so capture and input coordinates agree on scaled (125%/150%) displays.
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    match cmd {
        Some("install") => return service::install(),
        Some("uninstall") => return service::uninstall(),
        _ => {}
    }

    // Without admin rights the service's config can't be read; `info` then shows its public copy.
    if cmd == Some("info") && Config::load_or_create().is_err() {
        if let Ok(s) = std::fs::read_to_string(config::public_info_path()) {
            let v: serde_json::Value = serde_json::from_str(&s)?;
            let id = v["device_id"].as_str().unwrap_or("");
            if id.len() == 9 {
                println!("Device ID : {} {} {}", &id[0..3], &id[3..6], &id[6..9]);
            }
            println!("Server    : {}", v["server_url"].as_str().unwrap_or(""));
            println!("Password  : {}", if v["has_password"].as_bool() == Some(true) { "set" } else { "NOT SET" });
            println!("2FA       : {}", if v["totp"].as_bool() == Some(true) { "on" } else { "off" });
            println!("Config    : {} (service, admin only)", config::config_path().display());
            return Ok(());
        }
    }
    let mut cfg = Config::load_or_create()?;
    match cmd {
        Some("set-password") => {
            let pw = match args.get(1) {
                Some(p) => p.clone(),
                None => {
                    let a = prompt("New access password (min 10 chars): ")?;
                    let b = prompt("Repeat password: ")?;
                    if a != b {
                        bail!("passwords don't match");
                    }
                    a
                }
            };
            println!("Deriving key…");
            cfg.set_password(&pw)?;
            cfg.save()?;
            println!("Password saved to {}.", config::config_path().display());
            service::restart_if_installed();
            Ok(())
        }
        Some("enable-2fa") => {
            let secret = config::random_bytes::<20>();
            let b32 = auth::base32(&secret);
            let uri = format!(
                "otpauth://totp/RemoteDesk:{}?secret={b32}&issuer=RemoteDesk&digits=6&period=30",
                cfg.device_id
            );
            let qr = qrcode::QrCode::new(uri.as_bytes()).map_err(|e| anyhow::anyhow!("qr: {e:?}"))?;
            let img = qr
                .render::<qrcode::render::unicode::Dense1x2>()
                .dark_color(qrcode::render::unicode::Dense1x2::Light)
                .light_color(qrcode::render::unicode::Dense1x2::Dark)
                .quiet_zone(true)
                .build();
            println!("Scan this with Google Authenticator / Microsoft Authenticator / 1Password:\n\n{img}\n");
            println!("Or enter this key manually: {b32}\n");
            let code = prompt("Enter the 6-digit code shown in the app to confirm: ")?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() / 30;
            if ![now - 1, now, now + 1].iter().any(|&st| auth::totp(&secret, st) == code.trim()) {
                bail!("code didn't match. 2FA NOT enabled; try again (check the phone's clock).");
            }
            cfg.totp_secret = Some(config::hex(&secret));
            cfg.save()?;
            println!("2FA enabled. You'll need the 6-digit code each time you connect.");
            service::restart_if_installed();
            Ok(())
        }
        Some("disable-2fa") => {
            cfg.totp_secret = None;
            cfg.save()?;
            println!("2FA disabled.");
            service::restart_if_installed();
            Ok(())
        }
        Some("set-server") => {
            let Some(url) = args.get(1) else { bail!("usage: set-server <ws(s)://host/ws>") };
            if !(url.starts_with("ws://") || url.starts_with("wss://")) {
                bail!("server URL must start with ws:// or wss://");
            }
            cfg.server_url = url.clone();
            cfg.save()?;
            println!("Server set to {url}");
            service::restart_if_installed();
            Ok(())
        }
        Some("info") => {
            println!("Device ID : {}", cfg.pretty_id());
            println!("Server    : {}", cfg.server_url);
            println!("Password  : {}", if cfg.has_password() { "set" } else { "NOT SET" });
            println!("2FA       : {}", if cfg.totp_secret.is_some() { "on" } else { "off" });
            println!("Config    : {}", config::config_path().display());
            Ok(())
        }
        None | Some("run") | Some("helper") => {
            if !cfg.has_password() {
                bail!("no access password set. Run: remotedesk-agent set-password");
            }
            tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(run(cfg))
        }
        Some(other) => bail!(
            "unknown command '{other}'. Commands: install, uninstall, set-password, enable-2fa, disable-2fa, set-server, info, run"
        ),
    }
}

async fn run(cfg: Config) -> Result<()> {
    println!();
    println!("  RemoteDesk agent");
    println!("  Device ID: {}", cfg.pretty_id());
    println!("  Server   : {}", cfg.server_url);
    println!();
    let shared = Arc::new(Shared {
        config: Mutex::new(cfg),
        auth_guard: Mutex::new((0, None)),
        last_totp_step: Mutex::new(0),
        active: Mutex::new(None),
    });

    let mut backoff = 1u64;
    loop {
        match connect_once(&shared).await {
            Ok(()) => backoff = 1,
            Err(e) if e.to_string().contains("device-id-taken") => return Err(e),
            Err(e) => warn!("signaling: {e:#}"),
        }
        info!("reconnecting in {backoff}s");
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn connect_once(shared: &Arc<Shared>) -> Result<()> {
    let (url, device_id, secret) = {
        let c = shared.config.lock().unwrap();
        (c.server_url.clone(), c.device_id.clone(), c.secret.clone())
    };
    let (ws, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
    let (mut sink, mut stream) = ws.split();
    sink.send(Message::text(
        json!({"type": "host-register", "deviceId": device_id, "secret": secret}).to_string(),
    ))
    .await?;

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if sink.send(Message::text(m)).await.is_err() {
                break;
            }
        }
    });
    let pinger = {
        let tx = out_tx.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(25)).await;
                if tx.send(json!({"type": "ping"}).to_string()).is_err() {
                    break;
                }
            }
        })
    };

    let mut sessions: HashMap<String, mpsc::UnboundedSender<Value>> = HashMap::new();
    let result = loop {
        let Some(msg) = stream.next().await else { break Ok(()) };
        let msg = match msg {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(_)) => break Ok(()),
            Ok(_) => continue,
            Err(e) => break Err(e.into()),
        };
        let Ok(m) = serde_json::from_str::<Value>(&msg) else { continue };
        let sid = m["sessionId"].as_str().unwrap_or_default().to_owned();
        match m["type"].as_str().unwrap_or_default() {
            "registered" => info!("online - waiting for connections"),
            "error" => {
                let e = m["error"].as_str().unwrap_or("unknown");
                error!("server error: {e}");
                if e == "device-id-taken" {
                    break Err(anyhow::anyhow!("device-id-taken: another machine owns this ID"));
                }
            }
            "session" => {
                info!("incoming session {sid}");
                let ice: Vec<IceServerMsg> = serde_json::from_value(m["iceServers"].clone()).unwrap_or_default();
                let (tx, rx) = mpsc::unbounded_channel();
                sessions.retain(|_, s| !s.is_closed());
                sessions.insert(sid.clone(), tx);
                let (shared, out) = (shared.clone(), out_tx.clone());
                tokio::spawn(async move {
                    if let Err(e) = session::run(sid.clone(), ice, out, rx, shared).await {
                        warn!("session {sid}: {e:#}");
                    }
                });
            }
            "signal" => {
                if let Some(s) = sessions.get(&sid) {
                    let _ = s.send(m["data"].clone());
                }
            }
            "bye" => {
                if let Some(s) = sessions.remove(&sid) {
                    let _ = s.send(json!({"kind": "bye"}));
                }
            }
            _ => {}
        }
    };
    pinger.abort();
    writer.abort();
    result
}
