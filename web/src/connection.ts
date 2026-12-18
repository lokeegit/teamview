// WebRTC connection to a RemoteDesk host, negotiated through the signaling server.
export type ConnState =
  | { kind: "idle" }
  | { kind: "connecting"; step: string }
  | { kind: "connected"; width: number; height: number }
  | { kind: "error"; message: string };

type Listener = (s: ConnState) => void;

const ERRORS: Record<string, string> = {
  "device-offline": "That device is offline or the ID is wrong.",
  "rate-limited": "Too many attempts. Wait a minute and try again.",
  "peer-disconnected": "The remote device disconnected.",
};

export class RemoteConnection {
  private ws?: WebSocket;
  private pc?: RTCPeerConnection;
  private sessionId?: string;
  private pendingIce: RTCIceCandidateInit[] = [];
  private closed = false;
  ctl?: RTCDataChannel;
  mouse?: RTCDataChannel;
  stream?: MediaStream;
  state: ConnState = { kind: "idle" };
  rttMs?: number;
  private listeners = new Set<Listener>();
  private pingTimer?: number;

  constructor(private deviceId: string, private password: string, private totp = "") {}

  on(l: Listener) {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }

  private set(s: ConnState) {
    if (this.closed && s.kind !== "error") return;
    this.state = s;
    this.listeners.forEach((l) => l(s));
  }

  private fail(message: string) {
    this.set({ kind: "error", message });
    this.close();
  }

  connect() {
    this.set({ kind: "connecting", step: "Contacting server…" });
    const url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`;
    const ws = (this.ws = new WebSocket(url));
    ws.onopen = () => ws.send(JSON.stringify({ type: "connect", deviceId: this.deviceId }));
    ws.onerror = () => this.fail("Can't reach the RemoteDesk server.");
    ws.onclose = () => {
      if (this.state.kind === "connecting") this.fail("Connection to server lost.");
    };
    ws.onmessage = (e) => this.onSignal(JSON.parse(e.data));
  }

  private send(data: unknown) {
    this.ws?.send(JSON.stringify({ type: "signal", sessionId: this.sessionId, data }));
  }

  private async onSignal(m: any) {
    switch (m.type) {
      case "error":
        return this.fail(ERRORS[m.error] ?? `Server error: ${m.error}`);
      case "bye":
        if (this.state.kind !== "error") this.fail(ERRORS[m.reason] ?? "Session ended.");
        return;
      case "session":
        this.sessionId = m.sessionId;
        this.set({ kind: "connecting", step: "Negotiating connection…" });
        return this.createPeer(m.iceServers ?? []);
      case "signal": {
        const d = m.data;
        const pc = this.pc!;
        if (d.kind === "offer") {
          await pc.setRemoteDescription(d.sdp);
          const answer = await pc.createAnswer();
          await pc.setLocalDescription(answer);
          this.send({ kind: "answer", sdp: { type: answer.type, sdp: answer.sdp } });
          for (const c of this.pendingIce.splice(0)) await pc.addIceCandidate(c).catch(() => {});
        } else if (d.kind === "ice" && d.candidate?.candidate) {
          if (pc.remoteDescription) await pc.addIceCandidate(d.candidate).catch(() => {});
          else this.pendingIce.push(d.candidate);
        }
      }
    }
  }

  private createPeer(iceServers: RTCIceServer[]) {
    const pc = (this.pc = new RTCPeerConnection({ iceServers }));
    pc.onicecandidate = (e) => {
      if (e.candidate) this.send({ kind: "ice", candidate: e.candidate.toJSON() });
    };
    pc.ontrack = (e) => {
      // Ask the browser to play frames as soon as they arrive (lowest latency).
      const r = e.receiver as any;
      try {
        r.jitterBufferTarget = 0;
      } catch {}
      try {
        r.playoutDelayHint = 0;
      } catch {}
      this.stream = e.streams[0] ?? new MediaStream([e.track]);
    };
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === "connected" && this.state.kind === "connecting") {
        this.set({ kind: "connecting", step: "Checking password…" });
      }
      if (pc.connectionState === "failed") {
        this.fail("Couldn't establish a direct connection. A TURN relay server may be needed (see README).");
      }
    };
    pc.ondatachannel = (e) => {
      const ch = e.channel;
      if (ch.label === "mouse") this.mouse = ch;
      if (ch.label === "ctl") {
        this.ctl = ch;
        ch.onmessage = (ev) => this.onCtl(JSON.parse(ev.data));
        ch.onclose = () => {
          if (this.state.kind === "connected") this.fail("Session ended.");
        };
      }
    };
  }

  private async onCtl(m: any) {
    if (m.t === "hello") {
      if (m.totp && !this.totp) return this.fail("This PC requires a 6-digit 2FA code.");
      if (!crypto.subtle) return this.fail("Open RemoteDesk over HTTPS (or localhost) to log in securely.");
      try {
        this.set({ kind: "connecting", step: "Verifying…" });
        const proof = await this.proof(m);
        this.ctlSend({ t: "auth", proof });
      } catch (e) {
        this.fail(`Login failed: ${e}`);
      }
    } else if (m.t === "auth-ok") {
      this.password = "";
      this.totp = "";
      this.set({ kind: "connected", width: m.w, height: m.h });
      this.pingTimer = window.setInterval(() => this.ctlSend({ t: "ping", ts: performance.now() }), 2000);
    } else if (m.t === "auth-fail") {
      this.fail(m.retryIn > 0 ? `Wrong password or code. Locked for ${m.retryIn}s.` : "Wrong password or code.");
    } else if (m.t === "pong") {
      this.rttMs = Math.round(performance.now() - m.ts);
    }
  }

  // proof = HMAC-SHA256(PBKDF2(password), nonce | hostFingerprint | myFingerprint | totp).
  // The password never leaves this device, and the proof only verifies on the host if both sides
  // see the same DTLS fingerprints (i.e. nobody is in the middle).
  private async proof(h: { salt: string; iter: number; nonce: string }): Promise<string> {
    const enc = new TextEncoder();
    const fp = (sdp?: string) => sdp?.split(/\r?\n/).find((l) => l.startsWith("a=fingerprint:"))?.slice(14).trim().toLowerCase();
    const hostFp = fp(this.pc?.remoteDescription?.sdp);
    const myFp = fp(this.pc?.localDescription?.sdp);
    if (!hostFp || !myFp) throw new Error("no DTLS fingerprint");
    const unhex = (s: string) => new Uint8Array(s.match(/../g)!.map((b) => parseInt(b, 16)));
    const base = await crypto.subtle.importKey("raw", enc.encode(this.password), "PBKDF2", false, ["deriveBits"]);
    const bits = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: unhex(h.salt), iterations: h.iter }, base, 256);
    const key = await crypto.subtle.importKey("raw", bits, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
    const msg = `remotedesk-auth-v1|${h.nonce}|${hostFp}|${myFp}|${this.totp.replace(/\D/g, "")}`;
    const sig = new Uint8Array(await crypto.subtle.sign("HMAC", key, enc.encode(msg)));
    return Array.from(sig, (b) => b.toString(16).padStart(2, "0")).join("");
  }

  ctlSend(m: unknown) {
    if (this.ctl?.readyState === "open") this.ctl.send(JSON.stringify(m));
  }

  moveTo(x: number, y: number) {
    const ch = this.mouse?.readyState === "open" ? this.mouse : undefined;
    // Keep moves out of the reliable queue: a lost move is replaced by the next one.
    if (ch && ch.bufferedAmount < 16 * 1024) ch.send(JSON.stringify({ x, y }));
  }

  async stats(): Promise<{ fps?: number; kbps?: number; res?: string }> {
    if (!this.pc) return {};
    const out: { fps?: number; kbps?: number; res?: string } = {};
    const rep = await this.pc.getStats();
    rep.forEach((s: any) => {
      if (s.type === "inbound-rtp" && s.kind === "video") {
        out.fps = s.framesPerSecond;
        const prev = (this as any)._prevBytes as { b: number; t: number } | undefined;
        if (prev) out.kbps = Math.round(((s.bytesReceived - prev.b) * 8) / (s.timestamp - prev.t));
        (this as any)._prevBytes = { b: s.bytesReceived, t: s.timestamp };
        if (s.frameWidth) out.res = `${s.frameWidth}×${s.frameHeight}`;
      }
    });
    return out;
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.pingTimer);
    try {
      if (this.sessionId) this.ws?.send(JSON.stringify({ type: "bye", sessionId: this.sessionId }));
    } catch {}
    this.pc?.close();
    this.ws?.close();
  }
}
