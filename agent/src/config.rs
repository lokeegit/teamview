//! Persistent agent configuration.
//!
//! Location:
//!   * installed (service) mode: %ProgramData%\RemoteDesk\agent.json  (ACL: SYSTEM + Administrators)
//!   * portable mode:            %APPDATA%\RemoteDesk\agent.json
//!   * override:                 %REMOTEDESK_HOME%\agent.json

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set when running as the service or its helper (i.e. as SYSTEM).
pub static SYSTEM_MODE: AtomicBool = AtomicBool::new(false);

pub const PBKDF2_ITERATIONS: u32 = 600_000;

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    /// 9-digit public device ID shown to the user.
    pub device_id: String,
    /// Random secret proving to the signaling server that this machine owns the device ID.
    pub secret: String,
    /// PBKDF2-HMAC-SHA256(password, pw_salt, pw_iterations). The password itself is never stored
    /// and never sent over the network: controllers prove knowledge of it with an HMAC.
    #[serde(default)]
    pub pw_salt: Option<String>,
    #[serde(default)]
    pub pw_key: Option<String>,
    #[serde(default = "default_iter")]
    pub pw_iterations: u32,
    /// Optional TOTP (authenticator app) secret, hex encoded.
    #[serde(default)]
    pub totp_secret: Option<String>,
    /// Signaling server WebSocket URL, e.g. wss://remote.example.com/ws
    pub server_url: String,
    #[serde(default = "default_max_w")]
    pub max_width: usize,
    #[serde(default = "default_max_h")]
    pub max_height: usize,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_bitrate")]
    pub bitrate_kbps: u32,
}

fn default_iter() -> u32 {
    PBKDF2_ITERATIONS
}
fn default_max_w() -> usize {
    1920
}
fn default_max_h() -> usize {
    1080
}
fn default_fps() -> u32 {
    30
}
fn default_bitrate() -> u32 {
    6000
}

pub fn program_data_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("RemoteDesk")
}

pub fn user_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("RemoteDesk"))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("REMOTEDESK_HOME") {
        return PathBuf::from(h);
    }
    let pd = program_data_dir();
    if SYSTEM_MODE.load(Ordering::Relaxed) || pd.join("agent.json").exists() {
        return pd;
    }
    user_dir()
}

/// Non-secret copy of the service config (see `Config::write_public_info`).
pub fn public_info_path() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("RemoteDesk")
        .join("device.json")
}

pub fn config_path() -> PathBuf {
    config_dir().join("agent.json")
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("OS RNG unavailable");
    b
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

impl Config {
    pub fn load_or_create() -> Result<Self> {
        Self::load_from_or_create(config_path())
    }

    pub fn load_from_or_create(p: PathBuf) -> Result<Self> {
        if p.exists() {
            let s = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
            return Ok(serde_json::from_str(&s)?);
        }
        let n = u64::from_le_bytes(random_bytes::<8>());
        let cfg = Config {
            device_id: format!("{:09}", 100_000_000 + n % 900_000_000),
            secret: hex(&random_bytes::<32>()),
            pw_salt: None,
            pw_key: None,
            pw_iterations: PBKDF2_ITERATIONS,
            totp_secret: None,
            server_url: "ws://127.0.0.1:8080/ws".into(),
            max_width: default_max_w(),
            max_height: default_max_h(),
            fps: default_fps(),
            bitrate_kbps: default_bitrate(),
        };
        cfg.save_to(&p)?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    pub fn save_to(&self, p: &PathBuf) -> Result<()> {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(p, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("writing {} (run as Administrator?)", p.display()))?;
        if p.starts_with(program_data_dir()) {
            self.write_public_info();
        }
        Ok(())
    }

    /// The service's config is readable only by SYSTEM/Administrators. Publish the non-secret
    /// parts (ID, server, whether a password/2FA is set) so the desktop app can show them.
    pub fn write_public_info(&self) {
        let info = serde_json::json!({
            "device_id": self.device_id,
            "server_url": self.server_url,
            "has_password": self.has_password(),
            "totp": self.totp_secret.is_some(),
        });
        let p = public_info_path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(&p, info.to_string());
    }

    pub fn set_password(&mut self, pw: &str) -> Result<()> {
        if pw.chars().count() < 10 {
            return Err(anyhow!("password must be at least 10 characters"));
        }
        let salt = random_bytes::<16>();
        let mut key = [0u8; 32];
        pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pw.as_bytes(), &salt, PBKDF2_ITERATIONS, &mut key);
        self.pw_salt = Some(hex(&salt));
        self.pw_key = Some(hex(&key));
        self.pw_iterations = PBKDF2_ITERATIONS;
        Ok(())
    }

    pub fn has_password(&self) -> bool {
        self.pw_key.is_some() && self.pw_salt.is_some()
    }

    pub fn pretty_id(&self) -> String {
        let d = &self.device_id;
        format!("{} {} {}", &d[0..3], &d[3..6], &d[6..9])
    }
}
