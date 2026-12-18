# RemoteDesk

Self-hosted remote access to your Windows PC from any browser, on a laptop or a phone. It also
works when the PC is locked and after a reboot.
Plan and architecture: [`docs/RemoteDesk_Plan_and_Architecture.pdf`](docs/RemoteDesk_Plan_and_Architecture.pdf).

| Folder | What it is |
|---|---|
| `agent/` | Rust host agent: Windows service + SYSTEM helper, DXGI capture → H.264 → WebRTC, SendInput |
| `server/` | Signaling server (Node 24, runs TypeScript directly). Relays SDP/ICE, serves the web client |
| `web/` | React viewer (PWA): mouse, keyboard, touch gestures, toolbar |
| `deploy/` | Docker Compose for a VPS: Caddy (HTTPS) + signaling + coturn (TURN relay) |

## Quickest way: the desktop app

`desktop/` is an Electron app that does everything in one window. Build the installer with
`cd desktop && npm install && npm run dist`; it ends up at `desktop/dist/RemoteDesk Setup 0.3.0.exe`.

- **This PC:** runs the server, a Cloudflare quick tunnel (needs `cloudflared`) and the agent. It
  shows the Device ID, a link and a QR code for your phone. Closing the window keeps it running
  in the tray. It can also start with Windows.
- **Control a PC:** enter a Device ID and that PC's link, then type the password in the window
  that opens.
- If the agent is set to a VPS server (`set-server`), the app uses that server and the link stays
  fixed. If the Windows service is installed, the app only shows the service's status.

## Setup with your own server (permanent link, works on the lock screen)

### 1. Server (a small VPS, so the PC is reachable from anywhere)

1. Rent a VPS with a public IPv4 address (1 vCPU / 1 GB is enough) and point a domain at it
   (DNS A record).
2. Open these ports on the VPS firewall: `80/tcp, 443/tcp, 3478/tcp+udp, 5349/tcp, 49160-49999/udp`.
3. On the VPS:
   ```sh
   git clone <this repo> remotedesk && cd remotedesk/deploy
   cp .env.example .env    # set DOMAIN and TURN_SECRET (openssl rand -hex 32)
   docker compose up -d --build
   ```

### 2. The PC you want to control

Open **Terminal (Admin)** (right-click Start → Terminal (Admin)) and run:

```powershell
cd D:\pprojects\teamview\agent
cargo build --release
.\target\release\remotedesk-agent.exe install          # installs + starts the "RemoteDesk" service
cd "C:\Program Files\RemoteDesk"
.\remotedesk-agent.exe set-server wss://YOUR-DOMAIN/ws
.\remotedesk-agent.exe set-password                     # min 10 characters
.\remotedesk-agent.exe enable-2fa                       # optional, recommended: scan the QR code with an authenticator app
.\remotedesk-agent.exe info                             # note the 9-digit Device ID
```

Each command restarts the service automatically, so the change takes effect immediately.

**Keep the PC reachable:**
- Settings → System → Power → **Sleep: Never** when plugged in. A sleeping PC is offline.
  Locking is fine.
- Optional: in the BIOS, enable "Restore on AC power loss" so the PC comes back after a power cut.

### 3. Connect from your phone or laptop

Open `https://YOUR-DOMAIN`, then enter the Device ID, your password and your 2FA code. On the
phone, use **Add to Home screen** to install it like an app.

| Phone gesture | Action |
|---|---|
| Tap | Left click |
| Long press | Right click |
| Drag | Left-button drag |
| Two-finger drag | Scroll |
| ⌨ button | Phone keyboard |

The toolbar has **C-A-Del** (a real Ctrl+Alt+Del, for lock screens that require it), Win,
Alt+Tab, Esc and fullscreen. In fullscreen on a laptop, Chrome also passes Win, Alt+Tab and Esc
through to the remote PC.

## How "always on" works

- The **RemoteDesk service** runs as LocalSystem, starts with Windows, and Windows restarts it if
  it crashes.
- It launches a **helper** in the session currently on screen, also running as SYSTEM. The helper
  follows Windows as it switches between the normal desktop and the secure desktop (lock screen,
  login screen, UAC prompts), so you can see and control all of them. If the service stops, the
  helper is killed with it.
- The agent only makes **outbound** connections, so no ports need to be opened at the office.
- Logs: `C:\ProgramData\RemoteDesk\logs\`. Config: `C:\ProgramData\RemoteDesk\agent.json`
  (readable only by SYSTEM and Administrators).

## Security

- **The password never leaves your device.** The browser derives a key with PBKDF2 (600k rounds)
  and sends only an HMAC proof. That proof is bound to a fresh nonce and to the DTLS certificate
  fingerprints of this exact connection.
- **Protected against a hacked server.** If anything sits in the middle, even the signaling
  server itself, the two ends see different fingerprints and the proof fails.
- **Optional 2FA** (TOTP authenticator app). Codes can't be reused.
- **Lockout after failed logins:** from the 3rd failure, logins are blocked for 30 s, 60 s and so
  on, doubling each time, up to 1 h.
- **Nothing before login:** no video is sent and no input is accepted until login succeeds.
- **End-to-end encryption:** video and input are encrypted between your device and the PC, even
  when relayed through TURN.
- The web client must be opened over **HTTPS** (or `localhost`), because browsers only allow the
  crypto it needs on secure pages.
- Get your IT department's approval before running this on a work PC.

## Development

```sh
cd web && npm install && npx vite build
cd ../server && npm install && node src/index.ts            # http://localhost:8080
cd ../agent && cargo run --release -- set-password && cargo run --release   # console mode
```

Console mode (`run`) can't see the lock screen. Don't run it while the service is installed:
both would register the same Device ID and keep replacing each other.

Uninstall: `remotedesk-agent.exe uninstall` (Admin).
