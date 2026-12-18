// RemoteDesk desktop app.
// "This PC": runs the signaling server + a Cloudflare tunnel + the host agent, and shows the
//            Device ID and the public link (with a QR code for the phone).
// "Control a PC": opens a viewer window for another RemoteDesk PC.
const { app, BrowserWindow, Tray, Menu, ipcMain, shell, clipboard, nativeImage, Notification } = require("electron");
const { spawn, execFile } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const QRCode = require("qrcode");

const DEV = !app.isPackaged;
const ROOT = DEV ? path.join(__dirname, "..") : process.resourcesPath;
const P = {
  agent: DEV ? path.join(ROOT, "agent", "target", "release", "remotedesk-agent.exe") : path.join(ROOT, "remotedesk-agent.exe"),
  server: DEV ? path.join(__dirname, "build", "server.mjs") : path.join(ROOT, "server.mjs"),
  web: DEV ? path.join(ROOT, "web", "dist") : path.join(ROOT, "web"),
  icon: path.join(__dirname, "res", "icon.png"),
  tray: path.join(__dirname, "res", "tray.png"),
};
const PORT = 8080;
const LOCAL = `http://127.0.0.1:${PORT}`;
const STUN = "stun:stun.l.google.com:19302,stun:stun.cloudflare.com:3478";

if (!app.requestSingleInstanceLock()) app.quit();
app.setAppUserModelId("com.remotedesk.desktop");

// ---------------- settings ----------------
const settingsFile = () => path.join(app.getPath("userData"), "settings.json");
let settings = { share: true, lastLink: "", lastDevice: "" };
function loadSettings() {
  try { settings = { ...settings, ...JSON.parse(fs.readFileSync(settingsFile(), "utf8")) }; } catch {}
}
const saveSettings = () => fs.writeFileSync(settingsFile(), JSON.stringify(settings, null, 2));

// ---------------- state pushed to the UI ----------------
const state = {
  mode: "local",          // local (server+tunnel here) | remote (VPS server) | service (Windows service installed)
  deviceId: "", hasPassword: false, totp: false,
  server: "stopped", tunnel: "stopped", agent: "stopped",
  localServer: true,     // agent points at this PC's server -> run server + tunnel here
  link: "", qr: "", share: true, autostart: false, busy: "",
  log: [], error: "", cloudflared: true,
};
let win = null, tray = null, quitting = false;
function push() {
  if (win && !win.isDestroyed()) win.webContents.send("state", state);
  updateTray();
}
function log(line) {
  line = String(line).replace(/\x1b\[[0-9;]*m/g, "").trim();
  if (!line) return;
  state.log.push(`${new Date().toLocaleTimeString()}  ${line}`);
  if (state.log.length > 200) state.log.splice(0, state.log.length - 200);
  push();
}

// ---------------- helpers ----------------
const run = (file, args, input) => new Promise((resolve) => {
  const p = execFile(file, args, { windowsHide: true, timeout: 15000 }, (err, stdout, stderr) =>
    resolve({ code: err ? (err.code ?? 1) : 0, out: String(stdout) + String(stderr) }));
  if (input != null) { p.stdin.write(input); p.stdin.end(); }
});
async function healthy(base, ms = 3000) {
  try {
    const r = await fetch(`${base}/api/health`, { signal: AbortSignal.timeout(ms) });
    return r.ok ? await r.json() : null;
  } catch { return null; }
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function findCloudflared() {
  const c = [
    "C:\\Program Files (x86)\\cloudflared\\cloudflared.exe",
    "C:\\Program Files\\cloudflared\\cloudflared.exe",
    path.join(process.env.LOCALAPPDATA ?? "", "Microsoft", "WinGet", "Links", "cloudflared.exe"),
    path.join(ROOT, "cloudflared.exe"),
  ];
  for (const dir of (process.env.PATH ?? "").split(";")) if (dir) c.push(path.join(dir, "cloudflared.exe"));
  return c.find((f) => { try { return fs.statSync(f).isFile(); } catch { return false; } });
}

// Supervised child process: restarts with backoff until stopped.
class Proc {
  constructor(name, start) { this.name = name; this.start = start; this.child = null; this.want = false; this.backoff = 1000; }
  up() {
    if (this.want) return;
    this.want = true;
    this.spawn();
  }
  spawn() {
    if (!this.want || quitting) return;
    const c = (this.child = this.start());
    const t0 = Date.now();
    c.on("exit", (code) => {
      this.child = null;
      if (!this.want || quitting) return;
      if (Date.now() - t0 > 30000) this.backoff = 1000;
      log(`${this.name} stopped (code ${code}), restarting in ${Math.round(this.backoff / 1000)}s`);
      setTimeout(() => this.spawn(), this.backoff);
      this.backoff = Math.min(this.backoff * 2, 60000);
    });
    c.on("error", (e) => log(`${this.name}: ${e.message}`));
  }
  down() {
    this.want = false;
    if (this.child) { try { this.child.kill(); } catch {} this.child = null; }
  }
}
function lines(stream, fn) {
  let buf = "";
  stream.on("data", (d) => {
    buf += d;
    const parts = buf.split(/\r?\n/);
    buf = parts.pop();
    parts.forEach(fn);
  });
}

// ---------------- the three processes ----------------
let externalServer = false;
const server = new Proc("Server", () => {
  state.server = "starting"; push();
  const c = spawn(process.execPath, [P.server], {
    windowsHide: true,
    env: {
      ...process.env, ELECTRON_RUN_AS_NODE: "1", PORT: String(PORT), HOST: "127.0.0.1",
      DATA_DIR: path.join(app.getPath("userData"), "server-data"), WEB_DIR: P.web, STUN_URLS: STUN,
    },
  });
  lines(c.stdout, (l) => { if (/signaling on/.test(l)) { state.server = "running"; push(); } });
  lines(c.stderr, (l) => log(`server: ${l}`));
  c.on("exit", () => { state.server = "stopped"; push(); });
  return c;
});

let tunnelCheck = 0;
const tunnel = new Proc("Tunnel", () => {
  state.tunnel = "starting"; state.link = ""; state.qr = ""; push();
  const c = spawn(findCloudflared(), ["tunnel", "--no-autoupdate", "--url", `http://localhost:${PORT}`], { windowsHide: true });
  const onLine = (l) => {
    const m = l.match(/https:\/\/[a-z0-9-]+\.trycloudflare\.com/);
    if (m && !state.link) waitForLink(m[0], ++tunnelCheck);
  };
  lines(c.stdout, onLine);
  lines(c.stderr, onLine);
  c.on("exit", () => { state.tunnel = "stopped"; state.link = ""; state.qr = ""; push(); });
  return c;
});
// A fresh quick-tunnel hostname takes a few seconds to resolve; only show it once it works.
async function waitForLink(url, id) {
  for (let i = 0; i < 40 && id === tunnelCheck; i++) {
    if (await healthy(url, 4000)) {
      if (id !== tunnelCheck) return;
      await setLink(url);
      state.tunnel = "running";
      log(`Public link ready: ${url}`);
      push();
      return;
    }
    await sleep(2000);
  }
}
async function setLink(url) {
  state.link = url;
  state.qr = url ? await QRCode.toDataURL(url, { margin: 1, width: 220, color: { dark: "#0b1220", light: "#ffffff" } }) : "";
}

let sessions = 0;
const agent = new Proc("Agent", () => {
  state.agent = "starting"; push();
  const c = spawn(P.agent, ["run"], { windowsHide: true, env: { ...process.env, RUST_LOG: "info,rtc=warn,webrtc=warn,rtc_ice=error" } });
  const onLine = (l) => {
    if (/online - waiting/.test(l)) { state.agent = "online"; push(); }
    else if (/\] (signaling: |reconnecting in )/.test(l)) { state.agent = "connecting"; push(); }
    if (/no access password/.test(l)) { state.hasPassword = false; agent.down(); push(); }
    const m = l.match(/\] (.*)$/);
    const msg = m ? m[1] : l;
    if (/incoming session|failed authentication|authenticated|closed|online|signaling: /i.test(msg) && !/rtc_ice|driver/.test(l)) {
      log(`agent: ${msg}`);
      if (/authenticated|streaming/i.test(msg) && Notification.isSupported()) {
        new Notification({ title: "RemoteDesk", body: "Someone is now controlling this PC.", icon: P.icon }).show();
      }
    }
  };
  lines(c.stdout, onLine);
  lines(c.stderr, onLine);
  c.on("exit", () => { state.agent = "stopped"; push(); });
  return c;
});

// ---------------- orchestration ----------------
async function refreshInfo() {
  const svc = await run("sc.exe", ["query", "RemoteDesk"]);
  const r = await run(P.agent, ["info"]);
  const get = (k) => (r.out.match(new RegExp(`${k}\\s*:\\s*(.*)`)) ?? [])[1]?.trim() ?? "";
  state.deviceId = get("Device ID").replace(/\D/g, "");
  state.hasPassword = get("Password") === "set";
  state.totp = get("2FA") === "on";
  const srv = get("Server");
  state.localServer = !srv || /^wss?:\/\/(127\.0\.0\.1|localhost)[:/]/.test(srv);
  state.mode = svc.code === 0 ? "service" : state.localServer ? "local" : "remote";
  if (!state.localServer) await setLink(srv.replace(/^ws/, "http").replace(/\/ws\/?$/, ""));
  if (r.code !== 0 && !state.deviceId) state.error = r.out.trim().split("\n").pop();
  push();
}

async function startSharing() {
  state.error = "";
  await refreshInfo();
  if (state.localServer) {
    if (await healthy(LOCAL, 1500)) {
      externalServer = true;
      state.server = "running";
      log("Using the RemoteDesk server already running on this PC.");
    } else {
      externalServer = false;
      server.up();
    }
    if (findCloudflared()) { state.cloudflared = true; tunnel.up(); }
    else { state.cloudflared = false; state.error = "cloudflared is not installed, so there is no public link. Install it with: winget install Cloudflare.cloudflared"; }
  }
  if (state.mode !== "service" && state.hasPassword) agent.up();
  push();
}
function stopSharing() {
  agent.down(); tunnel.down(); server.down();
  tunnelCheck++;
  if (state.localServer) { state.link = ""; state.qr = ""; }
  state.tunnel = state.agent = "stopped";
  if (!externalServer) state.server = "stopped";
  push();
}

// ---------------- windows ----------------
function createWindow(show = true) {
  win = new BrowserWindow({
    width: 980, height: 660, minWidth: 820, minHeight: 560, show: false,
    title: "RemoteDesk", icon: P.icon, backgroundColor: "#0b1220", autoHideMenuBar: true,
    webPreferences: { preload: path.join(__dirname, "preload.js"), contextIsolation: true, sandbox: true },
  });
  win.loadFile(path.join(__dirname, "ui", "index.html"));
  win.once("ready-to-show", () => show && win.show());
  win.on("close", (e) => {
    if (!quitting) { e.preventDefault(); win.hide(); }
  });
  win.webContents.setWindowOpenHandler(({ url }) => { shell.openExternal(url); return { action: "deny" }; });
}
function showWindow() {
  if (!win || win.isDestroyed()) createWindow();
  win.show(); win.focus();
}

function openViewer(link, deviceId) {
  const v = new BrowserWindow({
    width: 1400, height: 860, title: `RemoteDesk - ${deviceId.replace(/(\d{3})(?=\d)/g, "$1 ")}`,
    icon: P.icon, backgroundColor: "#000000", autoHideMenuBar: true,
    webPreferences: { contextIsolation: true, sandbox: true },
  });
  v.loadURL(`${link.replace(/\/+$/, "")}/#id=${deviceId}`);
  v.webContents.on("page-title-updated", (e) => e.preventDefault());
  v.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  v.webContents.on("before-input-event", (_e, input) => {
    if (input.type === "keyDown" && input.key === "F11") v.setFullScreen(!v.isFullScreen());
  });
}

function updateTray() {
  if (!tray) return;
  const online = state.agent === "online" || state.mode === "service";
  tray.setToolTip(`RemoteDesk - ${online ? "online" : "offline"}${state.deviceId ? `\nID ${state.deviceId.replace(/(\d{3})(?=\d)/g, "$1 ")}` : ""}`);
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: "Open RemoteDesk", click: showWindow },
    { label: "Copy link", enabled: !!state.link, click: () => clipboard.writeText(state.link) },
    { type: "separator" },
    { label: state.share ? "Stop sharing this PC" : "Share this PC", enabled: state.mode !== "service", click: () => setShare(!state.share) },
    { label: "Start with Windows", type: "checkbox", checked: state.autostart, click: (i) => setAutostart(i.checked) },
    { type: "separator" },
    { label: "Quit", click: () => { quitting = true; app.quit(); } },
  ]));
}

function setShare(on) {
  state.share = settings.share = on;
  saveSettings();
  on ? startSharing() : stopSharing();
  push();
}
function setAutostart(on) {
  app.setLoginItemSettings({ openAtLogin: on, args: ["--hidden"] });
  state.autostart = on;
  push();
}

// Runs the agent with admin rights (Windows shows its UAC prompt). Resolves to the exit code.
function runElevated(args, visible) {
  const q = (x) => `'${String(x).replace(/'/g, "''")}'`;
  const ps = `try { $p = Start-Process -FilePath ${q(P.agent)} -ArgumentList ${q(args)} -Verb RunAs -Wait -PassThru` +
    `${visible ? "" : " -WindowStyle Hidden"}; exit $p.ExitCode } catch { exit 1223 }`;
  return new Promise((resolve) =>
    execFile("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", ps], { windowsHide: true }, (err) =>
      resolve(err ? (err.code ?? 1) : 0)));
}

async function enableService() {
  state.busy = "Installing… approve the Windows prompt."; state.error = ""; push();
  agent.down(); // the service takes over this Device ID
  const code = await runElevated("install", false);
  await refreshInfo();
  state.busy = "";
  if (state.mode !== "service") {
    state.error = code === 1223 ? "Cancelled: lock-screen access needs the admin prompt to be approved." : `Install failed (code ${code}).`;
    if (state.share && state.hasPassword) agent.up();
    push();
    return { ok: false };
  }
  log("Lock-screen access enabled (RemoteDesk service installed).");
  setAutostart(true); // the link (server + tunnel) lives in this app, so it must come back after a reboot
  if (state.share) await startSharing();
  push();
  return { ok: true };
}

// ---------------- IPC ----------------
ipcMain.handle("enable-service", () => enableService());
ipcMain.handle("get-state", () => ({ ...state, lastLink: settings.lastLink, lastDevice: settings.lastDevice }));
ipcMain.handle("share", (_e, on) => setShare(!!on));
ipcMain.handle("autostart", (_e, on) => setAutostart(!!on));
ipcMain.handle("copy", (_e, text) => clipboard.writeText(String(text)));
ipcMain.handle("open-logs", () => shell.openPath(path.join(app.getPath("userData"))));
ipcMain.handle("set-password", async (_e, pw) => {
  pw = String(pw ?? "");
  if (state.mode === "service") {
    // The service's config is admin-only: change it in an elevated console window.
    const code = await runElevated("set-password", true);
    await refreshInfo();
    if (code === 0) log("Access password changed.");
    return code === 0 ? { ok: true } : { ok: false, error: code === 1223 ? "Cancelled." : "Password not changed." };
  }
  if (pw.length < 10) return { ok: false, error: "Use at least 10 characters." };
  if (/[\r\n]/.test(pw)) return { ok: false, error: "Invalid character." };
  const wasRunning = agent.want;
  agent.down();
  const r = await run(P.agent, ["set-password"], `${pw}\n${pw}\n`);
  await refreshInfo();
  if (r.code !== 0 || !state.hasPassword) return { ok: false, error: r.out.trim().split("\n").pop() || "Couldn't save the password." };
  log("Access password changed.");
  if ((wasRunning || state.share) && state.mode !== "service") agent.up();
  return { ok: true };
});
ipcMain.handle("connect", (_e, link, id) => {
  link = String(link ?? "").trim();
  id = String(id ?? "").replace(/\D/g, "");
  if (!/^https?:\/\//.test(link)) link = `https://${link}`;
  try { link = new URL(link).origin; } catch { return { ok: false, error: "That link doesn't look right." }; }
  if (id.length !== 9) return { ok: false, error: "The Device ID has 9 digits." };
  settings.lastLink = link; settings.lastDevice = id; saveSettings();
  openViewer(link, id);
  return { ok: true };
});

// ---------------- lifecycle ----------------
app.on("second-instance", showWindow);
app.on("window-all-closed", () => {}); // keep running in the tray
app.on("before-quit", () => { quitting = true; agent.down(); tunnel.down(); server.down(); });

app.whenReady().then(async () => {
  loadSettings();
  state.share = settings.share;
  state.autostart = app.getLoginItemSettings({ args: ["--hidden"] }).openAtLogin;
  tray = new Tray(nativeImage.createFromPath(P.tray));
  tray.on("click", showWindow);
  createWindow(!process.argv.includes("--hidden"));
  if (!fs.existsSync(P.agent)) state.error = `Agent not found: ${P.agent}`;
  if (state.share) await startSharing();
  else await refreshInfo();
});
