import { useEffect, useRef, useState } from "react";
import { RemoteConnection, type ConnState } from "./connection";
import Viewer from "./Viewer";

export default function App() {
  // A link like https://host/#id=123456789 (used by the desktop app) pre-fills the Device ID.
  const [deviceId, setDeviceId] = useState(
    () => location.hash.match(/id=(\d{9})/)?.[1] ?? localStorage.getItem("rd.lastDevice") ?? "",
  );
  const [password, setPassword] = useState("");
  const [totp, setTotp] = useState("");
  const [state, setState] = useState<ConnState>({ kind: "idle" });
  const connRef = useRef<RemoteConnection | null>(null);

  useEffect(() => () => connRef.current?.close(), []);

  const connect = (e: React.FormEvent) => {
    e.preventDefault();
    const id = deviceId.replace(/\D/g, "");
    if (id.length !== 9 || !password) return;
    localStorage.setItem("rd.lastDevice", id);
    connRef.current?.close();
    const c = new RemoteConnection(id, password, totp);
    connRef.current = c;
    c.on(setState);
    c.connect();
    setPassword("");
    setTotp("");
  };

  const disconnect = () => {
    connRef.current?.close();
    connRef.current = null;
    setState({ kind: "idle" });
  };

  if (state.kind === "connected" && connRef.current) {
    return <Viewer conn={connRef.current} deviceId={deviceId.replace(/\D/g, "")} onDisconnect={disconnect} />;
  }

  const busy = state.kind === "connecting";
  return (
    <main className="login">
      <form className="card" onSubmit={connect}>
        <h1>
          <img src="/icon.svg" alt="" width={36} height={36} /> RemoteDesk
        </h1>
        <label>
          Device ID
          <input inputMode="numeric" autoComplete="off" placeholder="123 456 789" value={deviceId}
            onChange={(e) => setDeviceId(e.target.value)} disabled={busy} />
        </label>
        <label>
          Password
          <input type="password" autoComplete="current-password" value={password} autoFocus={deviceId.length > 0}
            onChange={(e) => setPassword(e.target.value)} disabled={busy} />
        </label>
        <label>
          2FA code <span className="hint">(if enabled)</span>
          <input inputMode="numeric" autoComplete="one-time-code" maxLength={6} placeholder="123456" value={totp}
            onChange={(e) => setTotp(e.target.value.replace(/\D/g, ""))} disabled={busy} />
        </label>
        <button type="submit" disabled={busy || deviceId.replace(/\D/g, "").length !== 9 || !password}>
          {busy ? state.step : "Connect"}
        </button>
        {busy && <button type="button" className="link" onClick={disconnect}>Cancel</button>}
        {state.kind === "error" && <p className="error">{state.message}</p>}
      </form>
    </main>
  );
}
