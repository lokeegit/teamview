const $ = (id) => document.getElementById(id);
const fmtId = (id) => (id ? id.replace(/(\d{3})(?=\d)/g, "$1 ") : "--- --- ---");
let S = null;
let autoOpened = false;

function render(s) {
  S = s;
  const svc = s.mode === "service";
  const online = !!s.link && (svc || s.agent === "online");
  const pill = $("status");
  if (!s.share) { pill.textContent = "Not sharing"; pill.className = "pill off"; }
  else if (!s.hasPassword && s.mode !== "service") { pill.textContent = "Password needed"; pill.className = "pill warn"; }
  else if (online) { pill.textContent = "Online"; pill.className = "pill on"; }
  else { pill.textContent = "Connecting…"; pill.className = "pill warn"; }

  $("share").checked = s.share;
  $("device-id").textContent = fmtId(s.deviceId);
  $("pw-needed").classList.toggle("hidden", s.hasPassword || s.mode === "service");
  if (!s.hasPassword && !svc && s.deviceId) { $("pw-form").classList.remove("hidden"); autoOpened = true; }
  else if (s.hasPassword && autoOpened) { $("pw-form").classList.add("hidden"); autoOpened = false; }
  $("lock-text").textContent = s.busy || (svc ? "✓ Enabled: works when this PC is locked, and after a reboot once you've signed in." :
    "Not enabled: you can't control this PC while it's locked.");
  $("lock-row").classList.toggle("ok", svc);
  $("lock-btn").classList.toggle("hidden", svc);
  $("lock-btn").disabled = !!s.busy || !s.hasPassword;

  const link = $("link");
  if (s.link) { link.textContent = s.link; link.classList.remove("muted"); }
  else if (!s.share) { link.textContent = "Sharing is off."; link.classList.add("muted"); }
  else if (s.mode === "local" && !s.cloudflared) { link.textContent = "No public link (cloudflared missing)."; link.classList.add("muted"); }
  else { link.textContent = "Creating a secure link…"; link.classList.add("muted"); }
  $("copy-link").disabled = !s.link;
  $("qr").classList.toggle("hidden", !s.qr);
  if (s.qr) $("qr").src = s.qr;

  $("mode-note").textContent =
    !s.localServer ? "Using your own server: the link never changes." :
    "The Device ID never changes. The quick link changes each time the app restarts. Keep this PC awake (Sleep: Never).";
  $("error").textContent = s.error || "";
  $("error").classList.toggle("hidden", !s.error);
  $("autostart").checked = s.autostart;

  const pre = $("log");
  const atEnd = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 4;
  pre.textContent = s.log.join("\n");
  if (atEnd) pre.scrollTop = pre.scrollHeight;
}

window.rd.onState(render);
window.rd.getState().then((s) => {
  render(s);
  $("c-link").value = s.lastLink || "";
  $("c-id").value = s.lastDevice ? fmtId(s.lastDevice) : "";
});

$("share").onchange = (e) => window.rd.share(e.target.checked);
$("autostart").onchange = (e) => window.rd.autostart(e.target.checked);
$("copy-id").onclick = () => S?.deviceId && flash($("copy-id"), window.rd.copy(S.deviceId));
$("copy-link").onclick = () => S?.link && flash($("copy-link"), window.rd.copy(S.link));
$("lock-btn").onclick = () => window.rd.enableService();
$("pw-btn").onclick = () => {
  if (S?.mode === "service") return window.rd.setPassword(""); // opens an admin console window
  $("pw-form").classList.toggle("hidden");
  $("pw1").focus();
};
$("pw-cancel").onclick = () => { if (S?.hasPassword) $("pw-form").classList.add("hidden"); };

function flash(btn, p) {
  const t = btn.textContent;
  p.then(() => { btn.textContent = "Copied ✓"; setTimeout(() => (btn.textContent = t), 1200); });
}

$("pw-form").onsubmit = async (e) => {
  e.preventDefault();
  const a = $("pw1").value, b = $("pw2").value, msg = $("pw-msg");
  msg.className = "msg";
  if (a.length < 10) return (msg.textContent = "Use at least 10 characters.", msg.classList.add("bad"));
  if (a !== b) return (msg.textContent = "The passwords don't match.", msg.classList.add("bad"));
  msg.textContent = "Saving…";
  const r = await window.rd.setPassword(a);
  $("pw1").value = $("pw2").value = "";
  if (r.ok) {
    msg.textContent = "Password saved.";
    msg.classList.add("good");
    setTimeout(() => { $("pw-form").classList.add("hidden"); msg.textContent = ""; }, 1200);
  } else {
    msg.textContent = r.error;
    msg.classList.add("bad");
  }
};

$("c-id").oninput = (e) => {
  const d = e.target.value.replace(/\D/g, "").slice(0, 9);
  e.target.value = d.replace(/(\d{3})(?=\d)/g, "$1 ");
};
$("connect").onsubmit = async (e) => {
  e.preventDefault();
  const r = await window.rd.connect($("c-link").value, $("c-id").value);
  const msg = $("c-msg");
  msg.className = "msg" + (r.ok ? "" : " bad");
  msg.textContent = r.ok ? "" : r.error;
};
