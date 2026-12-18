// KeyboardEvent.code -> PC/AT set-1 scan code. [scanCode, extended]
// Scan codes are layout-independent: the host's own keyboard layout decides the character.
const S: Record<string, [number, boolean]> = {};
const add = (codes: string[], start: number) => codes.forEach((c, i) => (S[c] = [start + i, false]));

S.Escape = [0x01, false];
add(["Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus", "Equal", "Backspace", "Tab"], 0x02);
add(["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "BracketLeft", "BracketRight", "Enter", "ControlLeft"], 0x10);
add(["KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote", "Backquote", "ShiftLeft", "Backslash"], 0x1e);
add(["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight", "NumpadMultiply", "AltLeft", "Space", "CapsLock"], 0x2c);
add(["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10"], 0x3b);
S.ScrollLock = [0x46, false];
add(["Numpad7", "Numpad8", "Numpad9", "NumpadSubtract", "Numpad4", "Numpad5", "Numpad6", "NumpadAdd", "Numpad1", "Numpad2", "Numpad3", "Numpad0", "NumpadDecimal"], 0x47);
S.IntlBackslash = [0x56, false];
S.F11 = [0x57, false];
S.F12 = [0x58, false];
S.IntlRo = [0x73, false];
S.IntlYen = [0x7d, false];

const ext: Record<string, number> = {
  NumpadEnter: 0x1c, ControlRight: 0x1d, NumpadDivide: 0x35, PrintScreen: 0x37, AltRight: 0x38,
  NumLock: 0x45, Home: 0x47, ArrowUp: 0x48, PageUp: 0x49, ArrowLeft: 0x4b, ArrowRight: 0x4d,
  End: 0x4f, ArrowDown: 0x50, PageDown: 0x51, Insert: 0x52, Delete: 0x53,
  MetaLeft: 0x5b, MetaRight: 0x5c, ContextMenu: 0x5d,
};
for (const [k, v] of Object.entries(ext)) S[k] = [v, true];

export function scanCode(code: string): [number, boolean] | undefined {
  return S[code];
}

export const SC = {
  ctrl: S.ControlLeft, alt: S.AltLeft, shift: S.ShiftLeft, win: S.MetaLeft, del: S.Delete,
  esc: S.Escape, tab: S.Tab, enter: S.Enter, backspace: S.Backspace,
  up: S.ArrowUp, down: S.ArrowDown, left: S.ArrowLeft, right: S.ArrowRight,
};
