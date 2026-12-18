"""Generates RemoteDesk_Plan_and_Architecture.pdf (run: python docs/build_pdf.py)."""
import math
import os

from reportlab.graphics.shapes import Drawing, Line, Polygon, Rect, String
from reportlab.lib import colors
from reportlab.lib.enums import TA_CENTER
from reportlab.lib.pagesizes import A4
from reportlab.lib.styles import ParagraphStyle, getSampleStyleSheet
from reportlab.lib.units import mm
from reportlab.pdfbase.pdfmetrics import stringWidth
from reportlab.platypus import (KeepTogether, PageBreak, Paragraph, SimpleDocTemplate,
                                Spacer, Table, TableStyle)

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "RemoteDesk_Plan_and_Architecture.pdf")

# ---------- palette ----------
NAVY = colors.HexColor("#14213D")
BLUE = colors.HexColor("#2F6FDE")
LIGHTBLUE = colors.HexColor("#E8F0FD")
TEAL = colors.HexColor("#138A72")
LIGHTTEAL = colors.HexColor("#E3F4F0")
ORANGE = colors.HexColor("#D9731A")
LIGHTORANGE = colors.HexColor("#FCEFE3")
GREY = colors.HexColor("#5B6170")
LIGHTGREY = colors.HexColor("#F2F3F5")
PURPLE = colors.HexColor("#6B4FBB")
LIGHTPURPLE = colors.HexColor("#EFEBFA")

# ---------- styles ----------
ss = getSampleStyleSheet()
H1 = ParagraphStyle("H1", parent=ss["Heading1"], fontName="Helvetica-Bold", fontSize=17,
                    textColor=NAVY, spaceBefore=6, spaceAfter=8)
H2 = ParagraphStyle("H2", parent=ss["Heading2"], fontName="Helvetica-Bold", fontSize=12.5,
                    textColor=BLUE, spaceBefore=10, spaceAfter=5)
BODY = ParagraphStyle("Body", parent=ss["BodyText"], fontName="Helvetica", fontSize=9.6,
                      leading=13.4, spaceAfter=5)
BUL = ParagraphStyle("Bul", parent=BODY, leftIndent=12, bulletIndent=2, spaceAfter=2)
CELL = ParagraphStyle("Cell", parent=BODY, fontSize=8.4, leading=10.8, spaceAfter=0)
CELLB = ParagraphStyle("CellB", parent=CELL, fontName="Helvetica-Bold")
CAP = ParagraphStyle("Cap", parent=BODY, fontSize=8.2, textColor=GREY, alignment=TA_CENTER,
                     spaceBefore=2, spaceAfter=10)
CALLOUT = ParagraphStyle("Callout", parent=BODY, fontSize=9.3, leading=13, textColor=NAVY)


def p(t, s=BODY):
    return Paragraph(t, s)


def bullets(items):
    return [Paragraph(i, BUL, bulletText="•") for i in items]


def table(rows, widths, header_bg=NAVY, zebra=True):
    data = [[Paragraph(str(c), CELLB if r == 0 else CELL) for c in row] for r, row in enumerate(rows)]
    data[0] = [Paragraph(f'<font color="white">{c}</font>', CELLB) for c in rows[0]]
    t = Table(data, colWidths=widths, repeatRows=1)
    st = [("BACKGROUND", (0, 0), (-1, 0), header_bg),
          ("VALIGN", (0, 0), (-1, -1), "TOP"),
          ("GRID", (0, 0), (-1, -1), 0.4, colors.HexColor("#C9CDD6")),
          ("TOPPADDING", (0, 0), (-1, -1), 3.5), ("BOTTOMPADDING", (0, 0), (-1, -1), 3.5),
          ("LEFTPADDING", (0, 0), (-1, -1), 4.5), ("RIGHTPADDING", (0, 0), (-1, -1), 4.5)]
    if zebra:
        for r in range(1, len(rows)):
            if r % 2 == 0:
                st.append(("BACKGROUND", (0, r), (-1, r), LIGHTGREY))
    t.setStyle(TableStyle(st))
    return t


def callout(text, bg=LIGHTBLUE, border=BLUE):
    t = Table([[Paragraph(text, CALLOUT)]], colWidths=[170 * mm])
    t.setStyle(TableStyle([("BACKGROUND", (0, 0), (-1, -1), bg),
                           ("LINEBEFORE", (0, 0), (0, -1), 3, border),
                           ("LEFTPADDING", (0, 0), (-1, -1), 8), ("RIGHTPADDING", (0, 0), (-1, -1), 8),
                           ("TOPPADDING", (0, 0), (-1, -1), 6), ("BOTTOMPADDING", (0, 0), (-1, -1), 6)]))
    return t


# ---------- diagram helpers ----------
def box(d, x, y, w, h, title, lines=(), fill=LIGHTBLUE, stroke=BLUE, tsize=8.5, lsize=7, bold=True):
    d.add(Rect(x, y, w, h, rx=5, ry=5, fillColor=fill, strokeColor=stroke, strokeWidth=1))
    ty = y + h - 12 if lines else y + h / 2 - tsize / 3
    d.add(String(x + w / 2, ty, title, fontName="Helvetica-Bold" if bold else "Helvetica",
                 fontSize=tsize, fillColor=NAVY, textAnchor="middle"))
    for i, ln in enumerate(lines):
        d.add(String(x + w / 2, ty - 11 - i * 9.2, ln, fontName="Helvetica", fontSize=lsize,
                     fillColor=GREY, textAnchor="middle"))


def group(d, x, y, w, h, label, stroke=GREY, fill=colors.white):
    d.add(Rect(x, y, w, h, rx=8, ry=8, fillColor=fill, strokeColor=stroke, strokeWidth=1,
               strokeDashArray=[4, 3]))
    d.add(String(x + 8, y + h - 13, label, fontName="Helvetica-Bold", fontSize=8.5, fillColor=stroke))


def arrow(d, x1, y1, x2, y2, color=GREY, width=1.1, dash=None, both=False, label=None,
          lx=0, ly=0, lsize=6.8, lcolor=None):
    d.add(Line(x1, y1, x2, y2, strokeColor=color, strokeWidth=width, strokeDashArray=dash))

    def head(xa, ya, xb, yb):
        a = math.atan2(yb - ya, xb - xa)
        s = 5.5
        d.add(Polygon([xb, yb,
                       xb - s * math.cos(a - 0.4), yb - s * math.sin(a - 0.4),
                       xb - s * math.cos(a + 0.4), yb - s * math.sin(a + 0.4)],
                      fillColor=color, strokeColor=color, strokeWidth=0.5))
    head(x1, y1, x2, y2)
    if both:
        head(x2, y2, x1, y1)
    if label:
        d.add(String((x1 + x2) / 2 + lx, (y1 + y2) / 2 + ly, label, fontName="Helvetica",
                     fontSize=lsize, fillColor=lcolor or color, textAnchor="middle"))


W = 170 * mm  # usable width ~482pt


def diagram_overview():
    d = Drawing(W, 330)
    # Cloud
    group(d, 4, 228, 474, 98, "CLOUD VPS  (your domain, public IP)", stroke=PURPLE, fill=colors.HexColor("#FBFAFE"))
    box(d, 14, 240, 100, 52, "Signaling / API", ["Node.js + WebSocket", "auth, presence, SDP relay"], LIGHTPURPLE, PURPLE)
    box(d, 132, 240, 100, 52, "PostgreSQL", ["users, devices,", "audit log"], LIGHTPURPLE, PURPLE)
    box(d, 250, 240, 100, 52, "coturn", ["STUN + TURN relay", "UDP 3478 / TLS 443"], LIGHTPURPLE, PURPLE)
    box(d, 368, 240, 100, 52, "Caddy (TLS)", ["HTTPS + WSS proxy,", "serves web client"], LIGHTPURPLE, PURPLE)
    arrow(d, 114, 266, 132, 266, PURPLE, both=True)
    arrow(d, 368, 300, 114, 300, PURPLE, dash=[2, 2], label="proxy", ly=3)

    # Host
    group(d, 4, 8, 168, 178, "OFFICE PC  (Windows 11)", stroke=TEAL, fill=colors.HexColor("#FAFDFC"))
    box(d, 14, 122, 148, 46, "Host Service (SYSTEM)", ["auto-start, survives reboot", "signaling client, auth, updater"], LIGHTTEAL, TEAL)
    box(d, 14, 62, 148, 50, "Session Helper", ["capture, encode, input, clipboard", "audio, files, WebRTC peer"], LIGHTTEAL, TEAL)
    box(d, 14, 18, 148, 34, "Tray App (user)", ["status, chat, consent, settings"], LIGHTTEAL, TEAL)
    arrow(d, 88, 122, 88, 112, TEAL, both=True)
    arrow(d, 88, 62, 88, 52, TEAL, both=True)

    # Clients
    group(d, 310, 8, 168, 178, "YOUR CONTROLLERS", stroke=ORANGE, fill=colors.HexColor("#FFFCF8"))
    box(d, 320, 122, 148, 46, "Home PC", ["Desktop app (Tauri)", "or any browser (web client)"], LIGHTORANGE, ORANGE)
    box(d, 320, 62, 148, 50, "Phone (Android / iOS)", ["PWA web client (Phase 1-4)", "native Flutter app (optional)"], LIGHTORANGE, ORANGE)
    box(d, 320, 18, 148, 34, "Any other browser", ["login + 2FA, then connect"], LIGHTORANGE, ORANGE)

    # Signaling links (dashed)
    arrow(d, 64, 186, 64, 240, PURPLE, dash=[3, 2], both=True, label="WSS (outbound only)", lx=36)
    arrow(d, 418, 186, 418, 240, PURPLE, dash=[3, 2], both=True, label="HTTPS + WSS", lx=-28)
    # P2P media
    arrow(d, 162, 92, 320, 92, BLUE, width=2.4, both=True)
    for i, t in enumerate(["Direct P2P WebRTC", "DTLS-SRTP, E2E encrypted"]):
        d.add(String(241, 102 - i * 26, t, fontName="Helvetica-Bold" if i == 0 else "Helvetica",
                     fontSize=7, fillColor=BLUE, textAnchor="middle"))
    # TURN fallback
    arrow(d, 150, 186, 270, 240, ORANGE, dash=[5, 3], width=1.4, both=True)
    arrow(d, 330, 240, 345, 186, ORANGE, dash=[5, 3], width=1.4, both=True)
    d.add(String(262, 208, "fallback relay via TURN", fontName="Helvetica-Oblique", fontSize=6.8,
                 fillColor=ORANGE, textAnchor="middle"))
    d.add(String(262, 199, "(still E2E encrypted)", fontName="Helvetica-Oblique", fontSize=6.8,
                 fillColor=ORANGE, textAnchor="middle"))
    return d


def diagram_agent():
    d = Drawing(W, 300)
    group(d, 4, 160, 474, 134, "SESSION 0  -  RemoteDesk Host Service (LocalSystem, auto-start, recovery = restart)", stroke=TEAL)
    items = [("Signaling Client", ["persistent WSS, heartbeat", "reconnect w/ backoff"]),
             ("Auth & Policy", ["device keys (Ed25519)", "allowlist, password, PAKE"]),
             ("Session Manager", ["spawns helper per session", "CreateProcessAsUser"]),
             ("Updater & Watchdog", ["signed updates", "health, crash dumps"])]
    for i, (t, ls) in enumerate(items):
        box(d, 14 + i * 116, 190, 106, 74, t, ls, LIGHTTEAL, TEAL)
    group(d, 4, 4, 474, 146, "ACTIVE CONSOLE SESSION  -  Session Helper (SYSTEM token, follows Default / Winlogon desktop)", stroke=BLUE)
    items2 = [("Capture", ["DXGI Desktop", "Duplication, cursor", "multi-monitor"]),
              ("Encoder", ["H.264 HW (MF/", "NVENC/QSV/AMF)", "OpenH264 fallback"]),
              ("WebRTC Peer", ["video + audio track", "data channels", "ICE / DTLS"]),
              ("Input Injector", ["SendInput, SendSAS", "BlockInput", "touch -> mouse map"]),
              ("Feature Modules", ["clipboard, files,", "chat, audio, shell,", "privacy screen"])]
    for i, (t, ls) in enumerate(items2):
        box(d, 12 + i * 93, 38, 84, 76, t, ls, LIGHTBLUE, BLUE, tsize=8)
    for i in range(2):
        arrow(d, 96 + i * 93, 76, 105 + i * 93, 76, BLUE, width=1.4)
    arrow(d, 291, 76, 282, 76, BLUE, width=1.4)
    d.add(String(241, 16, "IPC: named pipe (ACL: SYSTEM only)  -  Tray App talks to Service over a separate user-level pipe",
                 fontName="Helvetica-Oblique", fontSize=7, fillColor=GREY, textAnchor="middle"))
    arrow(d, 298, 190, 298, 114, TEAL, both=True, label="spawn / IPC", lx=26, ly=16)
    return d


def diagram_sequence():
    lanes = [("Controller (phone/PC)", ORANGE, LIGHTORANGE), ("Signaling Server", PURPLE, LIGHTPURPLE),
             ("Host Agent (office PC)", TEAL, LIGHTTEAL), ("STUN / TURN", GREY, LIGHTGREY)]
    d = Drawing(W, 400)
    xs = [60, 190, 320, 435]
    top = 385
    for (name, c, f), x in zip(lanes, xs):
        d.add(Rect(x - 52, top - 18, 104, 20, rx=4, ry=4, fillColor=f, strokeColor=c))
        d.add(String(x, top - 11, name, fontName="Helvetica-Bold", fontSize=7.6, fillColor=NAVY, textAnchor="middle"))
        d.add(Line(x, top - 18, x, 6, strokeColor=c, strokeWidth=0.8, strokeDashArray=[2, 2]))
    msgs = [
        (2, 1, "0. register device + heartbeat (WSS, always on)", PURPLE),
        (0, 1, "1. login: password + TOTP 2FA -> short-lived JWT", ORANGE),
        (0, 1, "2. connect(deviceId) + signed device challenge", ORANGE),
        (1, 2, "3. forward request (server checks account owns device)", PURPLE),
        (2, 2, "4. verify controller key / allowlist / PIN", TEAL),
        (2, 1, "5. SDP offer + DTLS fingerprint signed by host key", TEAL),
        (1, 0, "6. relay offer", PURPLE),
        (0, 1, "7. SDP answer + signed fingerprint", ORANGE),
        (1, 2, "8. relay answer", PURPLE),
        (0, 3, "9. ICE: gather candidates (srflx / relay)", GREY),
        (2, 3, "9. ICE: gather candidates", GREY),
        (0, 2, "10. ICE connectivity checks -> direct P2P path", BLUE),
        (0, 2, "11. DTLS handshake, verify pinned fingerprints", BLUE),
        (2, 0, "12. video/audio (SRTP) + data channels: input, clipboard, files", BLUE),
        (2, 1, "13. session start/stop -> audit log", TEAL),
    ]
    y = top - 36
    for a, b, label, c in msgs:
        if a == b:
            x = xs[a]
            d.add(Rect(x - 4, y - 8, 8, 14, fillColor=c, strokeColor=c))
            tw = stringWidth(label, "Helvetica", 7)
            d.add(Rect(x + 7, y - 5, tw + 4, 9, fillColor=colors.white, strokeColor=None))
            d.add(String(x + 9, y - 3, label, fontName="Helvetica", fontSize=7, fillColor=NAVY))
        else:
            w = 2.0 if c == BLUE else 1.0
            arrow(d, xs[a], y, xs[b], y, c, width=w, both=(c == BLUE and a != 2))
            mid = (xs[a] + xs[b]) / 2
            tw = stringWidth(label, "Helvetica", 7)
            d.add(Rect(mid - tw / 2 - 2, y + 2, tw + 4, 9, fillColor=colors.white, strokeColor=None))
            d.add(String(mid, y + 3.5, label, fontName="Helvetica", fontSize=7, fillColor=NAVY, textAnchor="middle"))
        y -= 24
    return d


def diagram_pipeline():
    d = Drawing(W, 170)
    row1 = [("DXGI Desktop", ["Duplication", "(GPU texture)"]), ("Dirty-rect +", ["cursor shape", "extraction"]),
            ("BGRA -> NV12", ["GPU shader /", "video processor"]), ("H.264 encode", ["HW, low-latency,", "CBR/VBR adaptive"]),
            ("RTP pack +", ["SRTP encrypt", "(WebRTC)"])]
    row2 = [("Render", ["<video> + cursor", "overlay, zoom/pan"]), ("HW decode", ["browser / OS", "decoder"]),
            ("Jitter buffer", ["low-latency", "playout delay 0"]), ("ICE transport", ["UDP direct, or", "TURN UDP/TCP/443"]),
            ("Congestion ctl", ["GCC / TWCC feedback", "-> bitrate, fps, scale"])]
    bw, gap = 84, 15.5
    for i, (t, ls) in enumerate(row1):
        x = 4 + i * (bw + gap)
        box(d, x, 108, bw, 52, t, ls, LIGHTTEAL, TEAL, tsize=8)
        if i < 4:
            arrow(d, x + bw, 134, x + bw + gap, 134, TEAL, width=1.4)
    for i, (t, ls) in enumerate(row2):
        x = 4 + i * (bw + gap)
        box(d, x, 22, bw, 52, t, ls, LIGHTORANGE, ORANGE, tsize=8)
        if i < 4:
            arrow(d, x + bw + gap, 48, x + bw, 48, ORANGE, width=1.4)
    last = 4 + 4 * (bw + gap) + bw / 2
    arrow(d, last, 108, last, 74, BLUE, width=1.8, label="network", lx=22)
    arrow(d, last - 28, 74, last - 28, 108, GREY, dash=[3, 2], label="RTCP feedback", lx=-34)
    d.add(String(4, 165, "HOST (office PC)", fontName="Helvetica-Bold", fontSize=8, fillColor=TEAL))
    d.add(String(4, 8, "CONTROLLER (home PC / phone)", fontName="Helvetica-Bold", fontSize=8, fillColor=ORANGE))
    return d


# ---------- page decorations ----------
def on_page(c, doc):
    c.saveState()
    if doc.page > 1:
        c.setFillColor(NAVY)
        c.rect(0, A4[1] - 14 * mm, A4[0], 14 * mm, stroke=0, fill=1)
        c.setFillColor(colors.white)
        c.setFont("Helvetica-Bold", 9)
        c.drawString(20 * mm, A4[1] - 9 * mm, "RemoteDesk  -  Plan & Architecture")
        c.setFont("Helvetica", 8)
        c.drawRightString(A4[0] - 20 * mm, A4[1] - 9 * mm, "v1.0  -  8 Dec 2026")
    c.setFillColor(GREY)
    c.setFont("Helvetica", 8)
    c.drawCentredString(A4[0] / 2, 10 * mm, f"Page {doc.page}")
    c.restoreState()


def cover():
    s = []
    s.append(Spacer(1, 50 * mm))
    s.append(p('<font size="30" color="#14213D"><b>RemoteDesk</b></font>', ParagraphStyle("t", leading=36)))
    s.append(Spacer(1, 6))
    s.append(p('<font size="15" color="#2F6FDE">A self-hosted TeamViewer-class remote access system</font>',
               ParagraphStyle("t2", leading=20)))
    s.append(Spacer(1, 4))
    s.append(p('<font size="12" color="#5B6170">Implementation Plan &amp; System Architecture</font>',
               ParagraphStyle("t3", leading=16)))
    s.append(Spacer(1, 18 * mm))
    s.append(callout(
        "<b>Goal:</b> reach and fully control this Windows PC from a home PC or a phone, at any time, "
        "even after a reboot, at the login screen, or when nobody is at the desk, with feature parity "
        "with TeamViewer's remote-control features and security at least as strong."))
    s.append(Spacer(1, 10 * mm))
    s.append(table([["Document", "Value"],
                    ["Version", "1.0 (initial plan)"],
                    ["Date", "8 December 2026"],
                    ["Host platform", "Windows 10 / 11 (x64)"],
                    ["Controller platforms", "Windows / macOS / Linux desktop, any modern browser, Android, iOS"],
                    ["Delivery", "5 phases, about 16 to 18 weeks for one full-time developer"]],
                   [45 * mm, 125 * mm]))
    s.append(PageBreak())
    return s


def build():
    s = cover()

    # 1. Executive summary
    s.append(p("1. Executive summary", H1))
    s.append(p("RemoteDesk has four parts: a <b>host agent</b> that runs as a Windows service on the office PC, a small "
               "<b>cloud rendezvous server</b> (signaling plus a TURN relay) on a cheap VPS, a <b>web client</b> that "
               "works in any desktop or mobile browser (installable as a PWA), and optional <b>native apps</b> (Tauri on "
               "desktop, Flutter on mobile). Screen video, audio, input and files travel over <b>WebRTC</b>, peer-to-peer "
               "where the networks allow it and through the TURN relay where they don't. All of it is end-to-end encrypted."))
    s.append(p("Key architectural decisions", H2))
    s.append(table([
        ["Decision", "Choice", "Why"],
        ["Transport", "WebRTC (ICE + DTLS-SRTP + SCTP data channels)",
         "Built-in NAT traversal, congestion control, encryption, and native support in every browser and phone. "
         "This is the main reason the client can be a web page."],
        ["Host agent language", "Rust (windows-rs, webrtc-rs / str0m)",
         "Memory-safe for a SYSTEM-level service, direct access to Win32/DXGI, small static binary."],
        ["Video codec", "H.264 via hardware encoder; AV1/H.265 later",
         "H.264 decodes in hardware on every phone and browser. HW encode keeps CPU use under 5%."],
        ["Always-on access", "Windows service (LocalSystem) + per-session helper",
         "Same model as TeamViewer: works at the login screen, on UAC prompts, and after reboots."],
        ["Client strategy", "Web client first (React + TS, PWA), then wrap it",
         "One codebase covers the home PC and the phone on day one. Tauri/Flutter add native keyboard capture later."],
        ["Server", "Node.js/TypeScript signaling + coturn + PostgreSQL on one VPS",
         "TURN needs raw UDP/TCP ports, so a VPS is required. Costs about $6 to $12 per month."],
        ["Identity", "Account + TOTP 2FA + per-device Ed25519 keys + pinned DTLS fingerprints",
         "Even a compromised signaling server can't impersonate the host or read the session."],
    ], [30 * mm, 52 * mm, 88 * mm]))
    s.append(Spacer(1, 8))
    s.append(callout(
        "<b>Before you build: two notes.</b><br/>"
        "<b>1. Company policy.</b> This looks like a work PC. Many companies prohibit unapproved remote-access "
        "software, and endpoint security may flag or block it. Get IT/security approval before installing the host agent.<br/>"
        "<b>2. Build vs. reuse.</b> RustDesk (open source, AGPL-3.0) already provides a self-hostable "
        "TeamViewer alternative with much of this feature set. If you only need the capability, self-hosting RustDesk "
        "takes an afternoon. Building RemoteDesk is worthwhile if you want full ownership, a custom security "
        "model, custom features, or the learning.",
        bg=LIGHTORANGE, border=ORANGE))
    s.append(PageBreak())

    # 2. Feature parity
    s.append(p("2. Feature parity with TeamViewer", H1))
    s.append(p("This covers TeamViewer's remote-access feature set. Phase numbers refer to the plan in section 10. "
               "Items marked <i>out of scope</i> belong to TeamViewer's separate business products (meetings, "
               "fleet management, AR) and are not needed for personal remote access."))
    feat = [
        ["TeamViewer feature", "RemoteDesk implementation", "Phase"],
        ["Remote control (view + mouse/keyboard)", "WebRTC video + input data channel; SendInput injection", "1"],
        ["Device ID + password connect", "9-digit device ID, one-time or permanent password (PAKE, never sent in clear)", "1"],
        ["Unattended access, start with Windows", "LocalSystem service, auto-start, service recovery = restart", "2"],
        ["Login screen / UAC / lock screen", "Helper follows Winlogon secure desktop; SendSAS for Ctrl+Alt+Del", "2"],
        ["Reboot and reconnect / Safe Mode", "Service auto-reconnects; optional Safe-Mode-with-Networking registration", "2"],
        ["Accounts, 2FA, trusted devices", "Account login + TOTP; new-device approval; Ed25519 device keys", "2"],
        ["Computers & Contacts (address book)", "Device list with online status, groups, aliases", "2"],
        ["File transfer (both directions)", "Chunked data-channel transfer with resume + SHA-256 check; drag-and-drop on desktop", "3"],
        ["Clipboard sync", "Text, rich text and images, both directions, toggleable", "3"],
        ["Multi-monitor", "Monitor picker, 'show all' mode, per-monitor streams", "3"],
        ["Remote audio / sound", "WASAPI loopback -> Opus -> WebRTC audio track", "3"],
        ["Chat", "Chat data channel, shown in tray app on the host", "3"],
        ["Quality settings (speed vs. quality)", "Bitrate/fps/resolution presets + automatic adaptation", "3"],
        ["Show black screen (privacy mode)", "Full-screen overlay with WDA_EXCLUDEFROMCAPTURE (hidden from the stream)", "3"],
        ["Disable remote input", "BlockInput() on host while session is active", "3"],
        ["Send Ctrl+Alt+Del / special keys", "SendSAS API + special-key toolbar", "3"],
        ["Session recording", "Client-side recording (MediaRecorder -> WebM/MP4)", "3"],
        ["Mobile control (touch, gestures)", "Trackpad and direct-touch modes, pinch-zoom, virtual keyboard, key bar", "4"],
        ["Remote reboot / shutdown / lock", "Commands via data channel, executed by the service", "3"],
        ["Wake-on-LAN", "Magic packet sent by another always-on device on the office LAN (see Risks)", "5"],
        ["Remote terminal / system info", "ConPTY shell -> xterm.js; process list, hardware info", "5"],
        ["Auto-update, signed binaries", "Signed MSI + signed update manifests", "5"],
        ["Connection log / audit", "Every session logged on server + host Event Log", "2"],
        ["Remote printing", "Deferred: use print-to-PDF + file transfer instead", "optional"],
        ["VPN mode", "Deferred: Tailscale/WireGuard covers this better", "optional"],
        ["Meetings, AR, fleet management", "Out of scope", "-"],
    ]
    s.append(table(feat, [52 * mm, 104 * mm, 14 * mm]))
    s.append(PageBreak())

    # 3. Architecture overview
    s.append(p("3. System architecture overview", H1))
    s.append(diagram_overview())
    s.append(p("Figure 1. Components and network paths. Dashed purple: signaling. Solid blue: media. Dashed orange: relay fallback.", CAP))
    s.append(p("The host agent only makes <b>outbound</b> connections (WSS on port 443 to the signaling server, plus "
               "outbound UDP/TCP for ICE). No inbound ports have to be opened on the office network, which is the same "
               "property that lets TeamViewer work behind corporate firewalls."))
    s.append(p("The signaling server never carries screen data. It authenticates users, tracks which devices are "
               "online, and relays the WebRTC offer/answer and ICE candidates. After that, the two peers connect "
               "directly. If both sides are behind symmetric NATs or UDP is blocked, traffic goes through coturn, and "
               "coturn only sees encrypted SRTP/SCTP packets."))
    s.append(p("Component responsibilities", H2))
    s.append(table([
        ["Component", "Runs on", "Responsibilities"],
        ["Host Service", "Office PC, Session 0, LocalSystem",
         "Keeps the signaling connection alive, authenticates incoming requests, spawns session helpers, handles "
         "power commands, applies updates, writes the audit log."],
        ["Session Helper", "Office PC, active console session",
         "Screen capture, encoding, WebRTC peer, input injection, clipboard, audio, file I/O, privacy screen."],
        ["Tray App", "Office PC, user session",
         "Shows the 'session active' indicator, chat, local settings, and the kill switch to end all sessions."],
        ["Signaling / API", "VPS (Docker)",
         "REST: auth, 2FA, device registry, address book. WebSocket: presence and SDP/ICE relay. Rate limiting, audit."],
        ["coturn", "VPS (host network)",
         "STUN for public-address discovery; TURN relay on UDP 3478, TCP 3478 and TLS 443. Short-lived HMAC credentials."],
        ["Web client (PWA)", "Browser on PC / phone",
         "Login, device list, session viewer, input capture, file manager, chat. Installable on the phone home screen."],
        ["Desktop app", "Home PC (Tauri)",
         "Wraps the web client and adds low-level keyboard hooks (Win key, Alt+Tab), native file drag-and-drop, and tray presence."],
        ["Mobile app (optional)", "Android / iOS (Flutter)",
         "Native gestures, hardware-keyboard support, background notifications, biometric unlock."],
    ], [30 * mm, 38 * mm, 102 * mm]))
    s.append(PageBreak())

    # 4. Host agent
    s.append(p("4. Host agent (Windows) in detail", H1))
    s.append(diagram_agent())
    s.append(p("Figure 2. Host agent process model.", CAP))
    s.append(p("Why two processes?", H2))
    s.append(p("Windows services run in Session 0, which is isolated and can't see or control the user's desktop. "
               "The service therefore uses <font face='Courier'>WTSGetActiveConsoleSessionId</font>, duplicates its own SYSTEM "
               "token, sets the session ID on it, and launches the helper with <font face='Courier'>CreateProcessAsUser</font> "
               "into the console session. Because the helper runs as SYSTEM, it can attach to the <b>Winlogon</b> secure "
               "desktop (<font face='Courier'>OpenInputDesktop</font> / <font face='Courier'>SetThreadDesktop</font>), so the login "
               "screen, lock screen and UAC prompts can be captured and controlled. When the active session changes "
               "(logon, logoff, fast user switching, RDP), the service gets <font face='Courier'>WTS_SESSION_*</font> "
               "notifications and respawns the helper."))
    s.append(p("Key Windows APIs", H2))
    s.append(table([
        ["Capability", "API / technique", "Notes"],
        ["Screen capture", "DXGI Desktop Duplication (IDXGIOutputDuplication)",
         "GPU-resident frames, dirty and move rects, separate cursor shape. Windows.Graphics.Capture is the fallback."],
        ["Encoding", "Media Foundation H.264 MFT; NVENC / QuickSync / AMF via MF",
         "Low-latency mode, no B-frames, keyframe on request (PLI). OpenH264 for software fallback."],
        ["Mouse / keyboard", "SendInput with scan codes; Unicode for text",
         "Scan codes preserve the keyboard layout. Pen/touch via InjectSyntheticPointerInput."],
        ["Ctrl+Alt+Del", "SendSAS (sas.dll)", "Requires the SoftwareSASGeneration policy, which the installer sets."],
        ["Privacy screen", "Topmost window + SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)",
         "Local screen goes black but the remote side still sees the real desktop."],
        ["Block local input", "BlockInput(TRUE)", "Released automatically by a real Ctrl+Alt+Del (safety)."],
        ["Audio", "WASAPI loopback capture", "48 kHz stereo -> Opus 64-128 kbps."],
        ["Clipboard", "AddClipboardFormatListener", "Loop suppression via sequence numbers."],
        ["Shell", "ConPTY (CreatePseudoConsole)", "PowerShell/cmd streamed to xterm.js."],
        ["Power", "InitiateShutdownW / LockWorkStation", "'Reboot and reconnect' flag stored before reboot."],
    ], [30 * mm, 62 * mm, 78 * mm]))
    s.append(PageBreak())

    # 5. Connection flow
    s.append(p("5. Connection flow", H1))
    s.append(diagram_sequence())
    s.append(p("Figure 3. Session establishment sequence.", CAP))
    s.append(p("Steps 2, 5 and 7 are what stop a compromised signaling server from mounting a man-in-the-middle attack. "
               "Each device signs its DTLS certificate fingerprint with its long-term Ed25519 key, and the other peer "
               "checks that signature against a key it pinned at pairing time. The server only relays signed blobs it "
               "can't forge. A typical setup completes in 300 to 1500 ms."))
    s.append(p("NAT traversal strategy", H2))
    s.extend(bullets([
        "<b>Direct (host candidates):</b> used when both devices are on the same LAN.",
        "<b>STUN (server-reflexive):</b> UDP hole punching. Works for most home and office NATs, and is the common case.",
        "<b>TURN UDP 3478:</b> used when one side has a symmetric NAT.",
        "<b>TURN TCP / TLS 443:</b> used on strict corporate or hotel networks that only allow HTTPS. It is slower, but it works almost anywhere.",
        "ICE restarts are triggered automatically on network changes (for example, a phone moving from Wi-Fi to 4G), so the session survives without a manual reconnect.",
    ]))
    s.append(PageBreak())

    # 6. Media pipeline
    s.append(p("6. Media pipeline and performance", H1))
    s.append(diagram_pipeline())
    s.append(p("Figure 4. End-to-end video pipeline.", CAP))
    s.extend(bullets([
        "<b>Zero-copy on the host:</b> frames stay on the GPU from capture through colour conversion to encode. CPU only touches the compressed bitstream.",
        "<b>Idle desktop costs nearly nothing:</b> if DXGI reports no dirty rects, no frame is encoded, so bandwidth drops to about 0 when nothing on screen changes.",
        "<b>Cursor sent separately:</b> the cursor shape and position travel on a data channel and are drawn locally, so the pointer feels instant even when video lags.",
        "<b>Adaptive quality:</b> WebRTC congestion control (GCC with transport-wide CC) sets the target bitrate. The host trades resolution and fps against it. The phone gets a downscaled stream matched to its screen.",
        "<b>Text-crisp mode:</b> for coding and spreadsheets, lower fps and raise QP precision. Optional 4:4:4 chroma comes later with H.265 or AV1.",
    ]))
    s.append(p("Performance targets", H2))
    s.append(table([
        ["Metric", "LAN", "Internet P2P", "Via TURN / mobile 4G"],
        ["Glass-to-glass latency", "&lt; 50 ms", "&lt; 120 ms", "&lt; 200 ms"],
        ["Frame rate (active)", "60 fps", "30-60 fps", "15-30 fps"],
        ["Bandwidth (1080p, typical office work)", "2-8 Mbps", "0.5-4 Mbps", "0.3-1.5 Mbps"],
        ["Host CPU (HW encode)", "&lt; 5%", "&lt; 5%", "&lt; 5%"],
        ["Time to connect", "&lt; 0.5 s", "&lt; 1.5 s", "&lt; 3 s"],
    ], [58 * mm, 30 * mm, 38 * mm, 44 * mm]))
    s.append(p("7. Data-channel protocol", H1))
    s.append(p("Data channels carry everything except audio and video. Messages are Protobuf-encoded with a 1-byte "
               "type prefix. Separate channels keep a large file transfer from delaying mouse input."))
    s.append(table([
        ["Channel", "Reliability", "Messages"],
        ["input", "unordered, maxRetransmits=0 for moves; reliable for keys/clicks",
         "MouseMove(abs/rel), MouseButton, Wheel, Key(scan, down/up), Text(unicode), Touch/Pen"],
        ["control", "reliable, ordered",
         "Hello/caps, MonitorList/Select, QualitySet, RequestKeyframe, PrivacyScreen, BlockInput, CAD, Power, Ping"],
        ["cursor", "unordered, unreliable", "CursorShape(id, png), CursorPos"],
        ["clipboard", "reliable, ordered", "ClipText, ClipHtml, ClipImage(png)"],
        ["file", "reliable, ordered (1 per transfer)", "List, Offer, Accept, Chunk(64 KB), Ack, Resume(offset), Done(sha256)"],
        ["chat / shell", "reliable, ordered", "ChatMsg; PtyOpen, PtyData, PtyResize, PtyClose"],
    ], [24 * mm, 56 * mm, 90 * mm]))
    s.append(PageBreak())

    # 8. Security
    s.append(p("8. Security model", H1))
    s.append(p("A remote-access tool that runs as SYSTEM is a high-value target, so security is designed in from Phase 1."))
    s.append(table([
        ["Layer", "Control"],
        ["Transport", "TLS 1.3 to the server (HSTS). WebRTC DTLS 1.2+/SRTP between peers, so media is E2E encrypted and TURN can't decrypt it."],
        ["Peer authenticity", "Ed25519 key pair per device, generated at install and stored with DPAPI (host) or WebCrypto non-extractable keys / Keystore / Secure Enclave (clients). DTLS fingerprints are signed and pinned."],
        ["User authentication", "Argon2id-hashed passwords, mandatory TOTP 2FA, optional passkeys (WebAuthn). Short-lived JWTs (15 min) with rotating refresh tokens."],
        ["Device authorization", "Only devices paired to your account can connect. A new controller device needs approval (email link + 2FA). An optional unattended PIN is verified with a PAKE (OPAQUE/SPAKE2), so it never travels over the wire."],
        ["Brute-force defence", "Rate limits per IP/account/device, exponential lockout, alert on repeated failures."],
        ["Visibility", "Tray indicator and toast on the host while a session is active, a local kill switch, a server audit log, and Windows Event Log entries."],
        ["Hardening", "Helper IPC pipe ACL limited to SYSTEM; no inbound ports; code signing (EV/OV) for binaries and installer; signed update manifests; dependency scanning in CI."],
        ["Server", "Firewall: only 443/tcp, 3478/udp+tcp, 49152-65535/udp (TURN relay range). Unattended upgrades, fail2ban, encrypted nightly DB backups."],
    ], [34 * mm, 136 * mm]))
    s.append(Spacer(1, 6))
    s.append(p("Threats considered", H2))
    s.append(table([
        ["Threat", "Mitigation"],
        ["Stolen account password", "TOTP 2FA + device pinning: a new device still needs approval."],
        ["Compromised signaling server", "Can't impersonate peers (signed fingerprints) and can't read media (E2E). Worst case is denial of service."],
        ["Stolen phone", "App lock with biometrics; revoke device from any other device or the web UI."],
        ["Malicious update", "Updates are verified against a pinned signing key before install."],
        ["Shoulder-surfing at the office", "Privacy screen + block input during sessions."],
    ], [50 * mm, 120 * mm]))
    s.append(PageBreak())

    # 9. Infra + stack
    s.append(p("9. Technology stack and deployment", H1))
    s.append(table([
        ["Area", "Technology"],
        ["Host agent", "Rust; windows-rs; webrtc-rs (or str0m); Media Foundation; openh264 crate; opus; prost (Protobuf); tokio; tracing"],
        ["Installer", "WiX v4 MSI (service registration, SAS policy, firewall rule for outbound only) + code signing"],
        ["Signaling / API", "Node.js 24 LTS, TypeScript, Fastify, ws, Zod, Prisma, PostgreSQL 17; otplib (TOTP); @simplewebauthn; argon2"],
        ["Relay", "coturn with REST-API shared-secret (time-limited TURN credentials)"],
        ["Edge", "Caddy 2 (automatic Let's Encrypt TLS, reverse proxy, serves the PWA)"],
        ["Web client", "React 19 + TypeScript + Vite, Tailwind, xterm.js, Workbox (PWA), native RTCPeerConnection"],
        ["Desktop client", "Tauri 2 (wraps the web client plus Rust keyboard hooks and file DnD)"],
        ["Mobile (optional)", "Flutter + flutter_webrtc, or Capacitor wrapping the PWA"],
        ["Ops", "Docker Compose on one VPS (2 vCPU / 4 GB, about $6-12/month), GitHub Actions CI, Uptime Kuma monitoring"],
    ], [34 * mm, 136 * mm]))
    s.append(p("Repository layout (monorepo)", H2))
    s.append(table([
        ["Path", "Contents"],
        ["agent/", "Rust workspace: service, helper, tray, shared crates (capture, encode, input, proto)"],
        ["server/", "Signaling + REST API (TypeScript), Prisma schema, migrations"],
        ["web/", "React PWA client (also the UI for Tauri)"],
        ["desktop/", "Tauri shell"],
        ["mobile/", "Flutter app (Phase 4+, optional)"],
        ["proto/", "Protobuf definitions shared by every component"],
        ["deploy/", "docker-compose.yml, Caddyfile, turnserver.conf, backup scripts"],
        ["installer/", "WiX MSI project, signing scripts"],
    ], [34 * mm, 136 * mm]))
    s.append(p("Hosting note: the web client is static and could be hosted anywhere (for example on Vercel). TURN needs "
               "raw UDP and TCP ports, though, so at least one VPS is required, and keeping everything on that one VPS "
               "is the simplest option.", BODY))
    s.append(PageBreak())

    # 10. Plan
    s.append(p("10. Implementation plan", H1))
    s.append(p("Estimates assume one experienced full-time developer. Each phase ends with something you can use, "
               "so you can control the PC from home at the end of Phase 1."))
    phases = [
        ["Phase", "Scope / deliverables", "Exit criteria", "Est."],
        ["0. Foundations",
         "Monorepo, CI, Protobuf schema; VPS + domain + Caddy + coturn + Postgres via Docker Compose; signaling skeleton with WebSocket presence.",
         "turnutils test passes; two browser tabs exchange data through the server.", "1 wk"],
        ["1. MVP remote control",
         "Rust agent as a console app: DXGI capture, HW H.264 encode, WebRTC peer, SendInput. Web client viewer with mouse/keyboard. Device ID + password (PAKE). Single monitor.",
         "Control the office PC from the home browser and from a phone browser at 30 fps with latency under 150 ms.", "4 wk"],
        ["2. Always-on + accounts",
         "Windows service + session helper; Winlogon/UAC/lock screen; reboot and reconnect; accounts, TOTP 2FA, device keys and pinning, device approval; address book; tray app; audit log; MSI installer.",
         "Reboot the PC remotely, log in at the Windows login screen from the phone, and survive 72 h unattended.", "4 wk"],
        ["3. Feature parity",
         "File transfer (resume), clipboard, multi-monitor, audio, chat, quality presets + adaptive, privacy screen, block input, Ctrl+Alt+Del, power commands, session recording, Tauri desktop app.",
         "Every feature-matrix row marked Phase 3 is demoed end-to-end.", "3-4 wk"],
        ["4. Mobile experience",
         "Touch UX: trackpad and direct modes, gestures (two-finger scroll/right-click, pinch-zoom), virtual keyboard + special-key bar, screen-fit, PWA install, reconnect on network change. Optional Flutter app.",
         "Comfortable 15-minute task on a phone over 4G with no desktop needed.", "2-3 wk"],
        ["5. Hardening + extras",
         "Code signing, signed auto-update, remote terminal, system info, Wake-on-LAN relay, passkeys, security review / pen test, backups, monitoring, docs.",
         "External security review has no high-severity findings; update rollout tested.", "2 wk"],
    ]
    s.append(table(phases, [27 * mm, 72 * mm, 56 * mm, 15 * mm]))
    s.append(Spacer(1, 8))
    s.append(p("Timeline", H2))
    s.append(gantt())
    s.append(p("Figure 5. Indicative schedule (weeks). Total: about 16 to 18 weeks.", CAP))
    s.append(PageBreak())

    # 11. Risks
    s.append(p("11. Risks and mitigations", H1))
    s.append(table([
        ["Risk", "Impact", "Mitigation"],
        ["Company IT policy forbids remote-access software", "High",
         "Get written approval first. If it's refused, use the company's sanctioned VPN/RDP instead."],
        ["Endpoint security (Defender/EDR) flags the agent", "High",
         "Code-sign binaries, avoid packers, and have IT allowlist the signed publisher."],
        ["Corporate firewall blocks UDP / non-443 traffic", "Medium",
         "TURN over TLS on 443 (looks like HTTPS); WebSocket signaling over 443."],
        ["Secure desktop (UAC/login) capture is fiddly", "Medium",
         "Prototype it in week 1 of Phase 2. DXGI duplication must be recreated on every desktop switch."],
        ["No hardware encoder (VM, old GPU)", "Low",
         "OpenH264 software fallback with lower fps and resolution."],
        ["PC is fully powered off", "Medium",
         "Wake-on-LAN needs a device on the same LAN (Raspberry Pi or router). Set BIOS 'restore on AC power loss'."],
        ["iOS Safari limits (background, keyboard)", "Low",
         "PWA covers most needs. The Flutter app in Phase 4 covers the rest."],
        ["Single VPS is a single point of failure", "Low",
         "Fine for personal use. Monitoring + auto-restart; existing P2P sessions survive brief server outages."],
    ], [56 * mm, 16 * mm, 98 * mm]))
    s.append(p("12. Immediate next steps", H1))
    s.extend(bullets([
        "Confirm with IT/security that a self-hosted remote-access agent is allowed on this PC.",
        "Decide whether to build (this plan) or self-host RustDesk now and build later.",
        "Register a domain and rent a small VPS with a public IPv4 address.",
        "Start Phase 0: scaffold the monorepo, deploy coturn + Caddy, define the Protobuf schema.",
        "Spike the two riskiest pieces in the first week: DXGI capture to HW H.264 to browser playback, and Winlogon desktop capture from a SYSTEM helper.",
    ]))
    return s


def gantt():
    d = Drawing(W, 150)
    weeks = 18
    x0, cw = 92, (W - 96) / weeks
    rows = [("0. Foundations", 0, 1, PURPLE), ("1. MVP remote control", 1, 4, BLUE),
            ("2. Always-on + accounts", 5, 4, TEAL), ("3. Feature parity", 9, 4, ORANGE),
            ("4. Mobile experience", 13, 3, colors.HexColor("#C0392B")), ("5. Hardening + extras", 16, 2, GREY)]
    for w in range(weeks + 1):
        d.add(Line(x0 + w * cw, 8, x0 + w * cw, 140, strokeColor=colors.HexColor("#E1E4EA"), strokeWidth=0.5))
        if w < weeks:
            d.add(String(x0 + w * cw + cw / 2, 136, str(w + 1), fontName="Helvetica", fontSize=6.5,
                         fillColor=GREY, textAnchor="middle"))
    for i, (name, start, dur, c) in enumerate(rows):
        y = 112 - i * 20
        d.add(String(0, y + 3, name, fontName="Helvetica", fontSize=7.5, fillColor=NAVY))
        d.add(Rect(x0 + start * cw, y, dur * cw, 12, rx=3, ry=3, fillColor=c, strokeColor=c))
    return d


if __name__ == "__main__":
    doc = SimpleDocTemplate(OUT, pagesize=A4, leftMargin=20 * mm, rightMargin=20 * mm,
                            topMargin=22 * mm, bottomMargin=18 * mm,
                            title="RemoteDesk - Plan & Architecture", author="RemoteDesk project")
    doc.build(build(), onFirstPage=on_page, onLaterPages=on_page)
    print("wrote", OUT)
