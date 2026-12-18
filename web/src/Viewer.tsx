import { useEffect, useRef, useState } from "react";
import type { RemoteConnection } from "./connection";
import { SC, scanCode } from "./keymap";

type Props = { conn: RemoteConnection; deviceId: string; onDisconnect: () => void };

const LONG_PRESS_MS = 550;
const DRAG_START_PX = 10;

export default function Viewer({ conn, deviceId, onDisconnect }: Props) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const kbRef = useRef<HTMLInputElement>(null);
  const [stats, setStats] = useState("");
  const [toolbar, setToolbar] = useState(true);

  // Attach the stream.
  useEffect(() => {
    const v = videoRef.current!;
    v.srcObject = conn.stream ?? null;
    v.play().catch(() => {});
  }, [conn]);

  // Stats line.
  useEffect(() => {
    const t = setInterval(async () => {
      const s = await conn.stats();
      setStats([s.res, s.fps != null ? `${Math.round(s.fps)} fps` : "", s.kbps != null ? `${(s.kbps / 1000).toFixed(1)} Mbps` : "", conn.rttMs != null ? `${conn.rttMs} ms` : ""].filter(Boolean).join(" · "));
    }, 1000);
    return () => clearInterval(t);
  }, [conn]);

  // Map a client point to normalised remote coordinates, accounting for letterboxing.
  const toRemote = (cx: number, cy: number): [number, number] | null => {
    const v = videoRef.current!;
    const r = v.getBoundingClientRect();
    const vw = v.videoWidth || 16, vh = v.videoHeight || 9;
    const scale = Math.min(r.width / vw, r.height / vh);
    const w = vw * scale, h = vh * scale;
    const x = (cx - r.left - (r.width - w) / 2) / w;
    const y = (cy - r.top - (r.height - h) / 2) / h;
    if (x < -0.01 || y < -0.01 || x > 1.01 || y > 1.01) return null;
    return [Math.min(1, Math.max(0, x)), Math.min(1, Math.max(0, y))];
  };

  // ---------- pointer input (mouse + touch) ----------
  useEffect(() => {
    const v = videoRef.current!;
    let pendingMove: [number, number] | null = null;
    let raf = 0;
    const flushMove = () => {
      raf = 0;
      if (pendingMove) conn.moveTo(...pendingMove);
      pendingMove = null;
    };
    const queueMove = (p: [number, number]) => {
      pendingMove = p;
      if (!raf) raf = requestAnimationFrame(flushMove);
    };
    const btn = (p: [number, number], b: number, down: boolean) => conn.ctlSend({ t: "btn", x: p[0], y: p[1], b, down });

    // Touch gesture state
    const touches = new Map<number, { x: number; y: number }>();
    let start: { x: number; y: number; t: number } | null = null;
    let dragging = false, consumed = false, scrollY = 0, scrollX = 0;
    let lpTimer = 0;
    const centroid = () => {
      let x = 0, y = 0;
      touches.forEach((p) => ((x += p.x), (y += p.y)));
      return { x: x / touches.size, y: y / touches.size };
    };
    let lastCentroid = { x: 0, y: 0 };

    const down = (e: PointerEvent) => {
      e.preventDefault();
      v.setPointerCapture(e.pointerId);
      if (e.pointerType !== "touch") {
        const p = toRemote(e.clientX, e.clientY);
        if (p) btn(p, e.button === 1 ? 1 : e.button === 2 ? 2 : 0, true);
        return;
      }
      touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (touches.size === 1) {
        start = { x: e.clientX, y: e.clientY, t: performance.now() };
        dragging = consumed = false;
        lpTimer = window.setTimeout(() => {
          const p = start && toRemote(start.x, start.y);
          if (p && !dragging) {
            conn.moveTo(...p);
            btn(p, 2, true);
            btn(p, 2, false);
            consumed = true;
            navigator.vibrate?.(20);
          }
        }, LONG_PRESS_MS);
      } else {
        // Second finger: switch to scrolling.
        clearTimeout(lpTimer);
        if (dragging && start) {
          const p = toRemote(start.x, start.y);
          if (p) btn(p, 0, false);
        }
        dragging = false;
        consumed = true;
        lastCentroid = centroid();
        scrollX = scrollY = 0;
      }
    };

    const move = (e: PointerEvent) => {
      if (e.pointerType !== "touch") {
        const p = toRemote(e.clientX, e.clientY);
        if (p) queueMove(p);
        return;
      }
      if (!touches.has(e.pointerId)) return;
      touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (touches.size >= 2) {
        const c = centroid();
        scrollY += (c.y - lastCentroid.y) * 3;
        scrollX += (c.x - lastCentroid.x) * 3;
        lastCentroid = c;
        const dy = Math.trunc(scrollY), dx = Math.trunc(-scrollX);
        if (Math.abs(dy) >= 30 || Math.abs(dx) >= 30) {
          conn.ctlSend({ t: "wheel", dx, dy });
          scrollX = scrollY = 0;
        }
        return;
      }
      if (!start || consumed) return;
      if (!dragging && Math.hypot(e.clientX - start.x, e.clientY - start.y) > DRAG_START_PX) {
        clearTimeout(lpTimer);
        dragging = true;
        const p0 = toRemote(start.x, start.y);
        if (p0) {
          conn.moveTo(...p0);
          btn(p0, 0, true);
        }
      }
      if (dragging) {
        const p = toRemote(e.clientX, e.clientY);
        if (p) queueMove(p);
      }
    };

    const up = (e: PointerEvent) => {
      if (e.pointerType !== "touch") {
        const p = toRemote(e.clientX, e.clientY);
        if (p) btn(p, e.button === 1 ? 1 : e.button === 2 ? 2 : 0, false);
        return;
      }
      touches.delete(e.pointerId);
      if (touches.size > 0) return;
      clearTimeout(lpTimer);
      const p = toRemote(e.clientX, e.clientY);
      if (dragging && p) {
        flushMove();
        btn(p, 0, false);
      } else if (!consumed && start && p) {
        const sp = toRemote(start.x, start.y) ?? p;
        conn.moveTo(...sp);
        btn(sp, 0, true);
        btn(sp, 0, false);
      }
      start = null;
      dragging = false;
    };

    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const k = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? 800 : 1.2;
      conn.ctlSend({ t: "wheel", dx: Math.round(e.deltaX * k), dy: Math.round(-e.deltaY * k) });
    };
    const noMenu = (e: Event) => e.preventDefault();

    v.addEventListener("pointerdown", down);
    v.addEventListener("pointermove", move);
    v.addEventListener("pointerup", up);
    v.addEventListener("pointercancel", up);
    v.addEventListener("wheel", wheel, { passive: false });
    v.addEventListener("contextmenu", noMenu);
    return () => {
      v.removeEventListener("pointerdown", down);
      v.removeEventListener("pointermove", move);
      v.removeEventListener("pointerup", up);
      v.removeEventListener("pointercancel", up);
      v.removeEventListener("wheel", wheel);
      v.removeEventListener("contextmenu", noMenu);
      cancelAnimationFrame(raf);
      clearTimeout(lpTimer);
    };
  }, [conn]);

  // ---------- keyboard ----------
  useEffect(() => {
    const pressed = new Map<string, [number, boolean]>();
    const key = (sc: [number, boolean], down: boolean) => conn.ctlSend({ t: "key", sc: sc[0], ext: sc[1], down });
    const releaseAll = () => {
      pressed.forEach((sc) => key(sc, false));
      pressed.clear();
    };

    const kd = (e: KeyboardEvent) => {
      if (e.isComposing || e.key === "Unidentified" || e.keyCode === 229) return; // soft keyboard: handled by beforeinput
      const sc = scanCode(e.code);
      if (sc) {
        e.preventDefault();
        pressed.set(e.code, sc);
        key(sc, true);
      } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        conn.ctlSend({ t: "text", s: e.key });
      } else if (e.key === "Backspace" || e.key === "Enter") {
        e.preventDefault();
        const s = e.key === "Enter" ? SC.enter : SC.backspace;
        key(s, true);
        key(s, false);
      }
    };
    const ku = (e: KeyboardEvent) => {
      const sc = pressed.get(e.code);
      if (sc) {
        e.preventDefault();
        pressed.delete(e.code);
        key(sc, false);
      }
    };

    // Phone soft keyboard
    const kb = kbRef.current!;
    const beforeInput = (e: InputEvent) => {
      if (e.inputType === "insertText" && e.data) conn.ctlSend({ t: "text", s: e.data });
      else if (e.inputType === "insertLineBreak") (key(SC.enter, true), key(SC.enter, false));
      else if (e.inputType === "deleteContentBackward") (key(SC.backspace, true), key(SC.backspace, false));
      else return;
      e.preventDefault();
    };
    const compEnd = (e: CompositionEvent) => {
      if (e.data) conn.ctlSend({ t: "text", s: e.data });
      kb.value = "";
    };

    window.addEventListener("keydown", kd);
    window.addEventListener("keyup", ku);
    window.addEventListener("blur", releaseAll);
    kb.addEventListener("beforeinput", beforeInput);
    kb.addEventListener("compositionend", compEnd);
    return () => {
      releaseAll();
      window.removeEventListener("keydown", kd);
      window.removeEventListener("keyup", ku);
      window.removeEventListener("blur", releaseAll);
      kb.removeEventListener("beforeinput", beforeInput);
      kb.removeEventListener("compositionend", compEnd);
    };
  }, [conn]);

  const combo = (...keys: [number, boolean][]) => {
    keys.forEach((k) => conn.ctlSend({ t: "key", sc: k[0], ext: k[1], down: true }));
    [...keys].reverse().forEach((k) => conn.ctlSend({ t: "key", sc: k[0], ext: k[1], down: false }));
  };

  const fullscreen = async () => {
    if (document.fullscreenElement) return document.exitFullscreen();
    await document.documentElement.requestFullscreen().catch(() => {});
    // In fullscreen, Chrome can capture Win/Alt+Tab/Esc for the remote side.
    (navigator as any).keyboard?.lock?.().catch(() => {});
  };

  return (
    <div className="viewer">
      <video ref={videoRef} className="screen" autoPlay playsInline muted />
      <input ref={kbRef} className="kb-proxy" autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} aria-label="Remote keyboard" />
      {toolbar ? (
        <div className="toolbar">
          <span className="tb-id">{deviceId.replace(/(\d{3})(?=\d)/g, "$1 ")}</span>
          <span className="tb-stats">{stats}</span>
          <div className="tb-buttons">
            <button onClick={() => kbRef.current?.focus()} title="Keyboard">⌨</button>
            <button onClick={() => conn.ctlSend({ t: "cad" })} title="Ctrl+Alt+Del">C-A-Del</button>
            <button onClick={() => combo(SC.win)} title="Windows key">Win</button>
            <button onClick={() => combo(SC.alt, SC.tab)} title="Alt+Tab">Alt+Tab</button>
            <button onClick={() => combo(SC.esc)}>Esc</button>
            <button onClick={fullscreen} title="Fullscreen">⛶</button>
            <button onClick={() => setToolbar(false)} title="Hide toolbar">▴</button>
            <button className="danger" onClick={onDisconnect}>Disconnect</button>
          </div>
        </div>
      ) : (
        <button className="tb-show" onClick={() => setToolbar(true)} title="Show toolbar">▾</button>
      )}
    </div>
  );
}
