// RemoteDesk signaling server.
// - Hosts (office PCs) keep a WebSocket open and register their device ID.
// - Controllers (browser / phone) ask to connect to a device ID.
// - The server only relays SDP/ICE between the two; it never sees screen data or passwords
//   (the device password is checked by the host over the end-to-end encrypted data channel).
import { createHmac, createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { createReadStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { extname, join, normalize, resolve } from "node:path";
import { WebSocketServer, type WebSocket } from "ws";

const PORT = Number(process.env.PORT ?? 8080);
const HOST = process.env.HOST ?? "0.0.0.0";
const DATA_DIR = resolve(process.env.DATA_DIR ?? join(import.meta.dirname, "..", "data"));
const WEB_DIR = resolve(process.env.WEB_DIR ?? join(import.meta.dirname, "..", "..", "web", "dist"));
// TURN (coturn "use-auth-secret" mode). Comma-separated URLs, e.g. "turn:example.com:3478,turns:example.com:443?transport=tcp"
const TURN_URLS = (process.env.TURN_URLS ?? "").split(",").map((s) => s.trim()).filter(Boolean);
const TURN_SECRET = process.env.TURN_SECRET ?? "";
const STUN_URLS = (process.env.STUN_URLS ?? "").split(",").map((s) => s.trim()).filter(Boolean);

type IceServer = { urls: string[]; username?: string; credential?: string };

function iceServers(): IceServer[] {
  const out: IceServer[] = [];
  if (STUN_URLS.length) out.push({ urls: STUN_URLS });
  if (TURN_URLS.length && TURN_SECRET) {
    const username = `${Math.floor(Date.now() / 1000) + 12 * 3600}:rd`; // valid 12h
    const credential = createHmac("sha1", TURN_SECRET).update(username).digest("base64");
    out.push({ urls: TURN_URLS, username, credential });
  }
  return out;
}

// ---------- device registry (device ID -> hash of the host's secret) ----------
mkdirSync(DATA_DIR, { recursive: true });
const REGISTRY_FILE = join(DATA_DIR, "devices.json");
const registry: Record<string, { secretHash: string; firstSeen: string; lastSeen: string }> =
  existsSync(REGISTRY_FILE) ? JSON.parse(readFileSync(REGISTRY_FILE, "utf8")) : {};
const saveRegistry = () => writeFileSync(REGISTRY_FILE, JSON.stringify(registry, null, 2));
const sha256 = (s: string) => createHash("sha256").update(s).digest();

function claimOrVerify(deviceId: string, secret: string): boolean {
  const h = sha256(secret);
  const now = new Date().toISOString();
  const entry = registry[deviceId];
  if (!entry) {
    registry[deviceId] = { secretHash: h.toString("hex"), firstSeen: now, lastSeen: now };
    saveRegistry();
    return true;
  }
  const ok = timingSafeEqual(Buffer.from(entry.secretHash, "hex"), h);
  if (ok) {
    entry.lastSeen = now;
    saveRegistry();
  }
  return ok;
}

// ---------- live state ----------
type Peer = WebSocket & { alive?: boolean; role?: "host" | "client"; deviceId?: string; ip?: string };
const hosts = new Map<string, Peer>(); // deviceId -> host socket
const sessions = new Map<string, { host: Peer; client: Peer; deviceId: string }>();

// simple fixed-window rate limiter
const buckets = new Map<string, { n: number; reset: number }>();
function allow(key: string, max: number, windowMs: number): boolean {
  const now = Date.now();
  const b = buckets.get(key);
  if (!b || b.reset < now) {
    buckets.set(key, { n: 1, reset: now + windowMs });
    return true;
  }
  return ++b.n <= max;
}
setInterval(() => {
  const now = Date.now();
  for (const [k, b] of buckets) if (b.reset < now) buckets.delete(k);
}, 60_000).unref();

const send = (ws: WebSocket, msg: unknown) => ws.readyState === ws.OPEN && ws.send(JSON.stringify(msg));
const log = (...a: unknown[]) => console.log(new Date().toISOString(), ...a);

function endSession(id: string, reason: string) {
  const s = sessions.get(id);
  if (!s) return;
  sessions.delete(id);
  send(s.host, { type: "bye", sessionId: id, reason });
  send(s.client, { type: "bye", sessionId: id, reason });
  log(`session ${id} ended (${reason})`);
}

function onMessage(ws: Peer, raw: string) {
  let m: any;
  try {
    m = JSON.parse(raw);
  } catch {
    return;
  }
  if (typeof m?.type !== "string") return;

  switch (m.type) {
    case "host-register": {
      const { deviceId, secret } = m;
      if (!/^\d{9}$/.test(deviceId ?? "") || typeof secret !== "string" || secret.length < 32) {
        return send(ws, { type: "error", error: "bad-register" });
      }
      if (!allow(`reg:${ws.ip}`, 10, 60_000)) return send(ws, { type: "error", error: "rate-limited" });
      if (!claimOrVerify(deviceId, secret)) {
        log(`rejected host registration for ${deviceId} from ${ws.ip}`);
        return send(ws, { type: "error", error: "device-id-taken" });
      }
      const old = hosts.get(deviceId);
      if (old && old !== ws) old.close(4000, "replaced");
      ws.role = "host";
      ws.deviceId = deviceId;
      hosts.set(deviceId, ws);
      log(`host ${deviceId} online from ${ws.ip}`);
      return send(ws, { type: "registered", deviceId });
    }

    case "connect": {
      const deviceId = String(m.deviceId ?? "").replace(/\D/g, "");
      if (!allow(`conn:${ws.ip}`, 20, 60_000)) return send(ws, { type: "error", error: "rate-limited" });
      const host = hosts.get(deviceId);
      if (!host) return send(ws, { type: "error", error: "device-offline" });
      ws.role = "client";
      const sessionId = randomBytes(12).toString("base64url");
      sessions.set(sessionId, { host, client: ws, deviceId });
      const ice = iceServers();
      send(ws, { type: "session", sessionId, iceServers: ice });
      send(host, { type: "session", sessionId, iceServers: ice });
      log(`session ${sessionId}: ${ws.ip} -> ${deviceId}`);
      return;
    }

    case "signal": {
      const s = sessions.get(m.sessionId);
      if (!s) return send(ws, { type: "bye", sessionId: m.sessionId, reason: "unknown-session" });
      const target = ws === s.host ? s.client : ws === s.client ? s.host : null;
      if (!target) return;
      return send(target, { type: "signal", sessionId: m.sessionId, data: m.data });
    }

    case "bye": {
      const s = sessions.get(m.sessionId);
      if (s && (s.host === ws || s.client === ws)) endSession(m.sessionId, m.reason ?? "closed");
      return;
    }

    case "ping":
      return send(ws, { type: "pong" });
  }
}

// ---------- HTTP (API + static web client) ----------
const MIME: Record<string, string> = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css",
  ".svg": "image/svg+xml", ".png": "image/png", ".json": "application/json",
  ".webmanifest": "application/manifest+json", ".ico": "image/x-icon",
};

function serveStatic(req: IncomingMessage, res: ServerResponse) {
  const url = new URL(req.url ?? "/", "http://x");
  let file = normalize(join(WEB_DIR, decodeURIComponent(url.pathname)));
  if (!file.startsWith(WEB_DIR)) {
    res.writeHead(403).end();
    return;
  }
  if (!existsSync(file) || statSync(file).isDirectory()) file = join(WEB_DIR, "index.html");
  if (!existsSync(file)) {
    res.writeHead(404, { "content-type": "text/plain" }).end("Web client not built. Run: npm run build (in web/)");
    return;
  }
  res.writeHead(200, {
    "content-type": MIME[extname(file)] ?? "application/octet-stream",
    "x-content-type-options": "nosniff",
    "referrer-policy": "no-referrer",
    "cache-control": file.includes(`${join("assets", "")}`) ? "public, max-age=31536000, immutable" : "no-cache",
  });
  createReadStream(file).pipe(res);
}

const server = createServer((req, res) => {
  if (req.url === "/api/health") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ ok: true, hostsOnline: hosts.size, sessions: sessions.size }));
    return;
  }
  serveStatic(req, res);
});

const wss = new WebSocketServer({ server, path: "/ws", maxPayload: 256 * 1024 });
wss.on("connection", (ws: Peer, req) => {
  ws.alive = true;
  ws.ip = (req.headers["x-forwarded-for"] as string | undefined)?.split(",")[0].trim() ?? req.socket.remoteAddress;
  ws.on("pong", () => (ws.alive = true));
  ws.on("message", (d) => onMessage(ws, d.toString()));
  ws.on("close", () => {
    if (ws.role === "host" && ws.deviceId && hosts.get(ws.deviceId) === ws) {
      hosts.delete(ws.deviceId);
      log(`host ${ws.deviceId} offline`);
    }
    for (const [id, s] of sessions) if (s.host === ws || s.client === ws) endSession(id, "peer-disconnected");
  });
});

// heartbeat: drop dead sockets (e.g. laptop lid closed, network dropped)
setInterval(() => {
  for (const ws of wss.clients as Set<Peer>) {
    if (!ws.alive) {
      ws.terminate();
      continue;
    }
    ws.alive = false;
    ws.ping();
  }
}, 20_000).unref();

server.listen(PORT, HOST, () => log(`RemoteDesk signaling on http://${HOST}:${PORT}  (web: ${WEB_DIR})`));
