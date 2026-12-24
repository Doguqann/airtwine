// Stands in for the program, so that the pages can be looked at in a browser. See shots.py.
const scene = new URLSearchParams(location.search).get("scene") ?? "talk";
const now = Date.now();
const at = (minutes) => now - minutes * 6e4;
const phone = { id: "a", name: "Galaxy A32", phone: true, online: true, route: "local", battery: 64, charging: false, ringing: false };
const file = (id, name, size, more) => ({ id, device: "a", time: at(3), incoming: true, kind: "file", name, size, done: size, state: "finished", path: "C:\\x", ...more });
const items = [
  { id: "1", device: "a", time: at(1600), incoming: false, kind: "text", text: "B blok, kat 4, kapı 12" },
  file("2", "Fizik_lab_raporu.docx", 2516582, { time: at(1590), incoming: false }),
  { id: "3", device: "a", time: at(62), incoming: true, kind: "link", url: "https://www.google.com/maps/search/hal%C4%B1+saha" },
  file("4", "IMG_20261223_194512.jpg", 3984588, { time: at(20) }),
  file("5", "Çok uzun bir adı olan ders kaydı 23 Aralık 2026 bölüm 2.mp4", 734003200, { time: at(2), incoming: false, state: "running", done: 251658240 }),
  file("6", "notlar.pdf", 48234567, { time: at(1), state: "not-saved", done: 1000, path: null }),
];
const base = { ready: true, name: "Dizüstü", version: "0.1.1", theme: "dark", downloads: "C:\\Users\\deneme\\Downloads\\Airtwine", autostart: false, devices: [phone], items, pairing: null, shared: [], explorer: false, language: "system", choices: { mutes: [], night: { on: true, from: 1380, to: 420 }, history: true, history_keys: "none", battery_alerts: true, battery_high: false } };
const notices = { all: [{ id: "n1", device: "a", app: "Mesajlar", title: "Ece", text: "Akşam geliyor musun?", time: at(1), can_reply: true, picture: null, lines: [], unread: 1, muted: false, gone: false }], clicked: null };
const cells = Array.from({ length: 45 * 45 }, (_, i) => ((i * 7919) % 13 < 6 ? `M${i % 45} ${(i / 45) | 0}h1v1h-1z` : "")).join("");
const pairing = { qr: { size: 45, path: cells }, code: "AIRTWINE:X", until: now + 1e5, asked: null };
const scenes = {
  talk: base,
  light: { ...base, theme: "light" },
  away: { ...base, devices: [{ ...phone, online: false, route: null }], items: [file("7", "tatil.zip", 90234567, { incoming: false, state: "waiting", done: 40234567 }), file("8", "sunum.pptx", 90234567, { incoming: false, state: "needs-consent", done: 0 })] },
  empty: { ...base, items: [] },
  add: { ...base, devices: [], items: [], pairing },
  ask: { ...base, devices: [], items: [], pairing: { ...pairing, asked: { id: "b", name: "Galaxy A32", code: "408137" } } },
  settings: base,
  none: { ...base, devices: [], items: [] },
  // An address that nobody can make readable must not take the page with it.
  broken: { ...base, items: [{ ...items[2], url: "https://www.example.com/%E0%A4%A" }, items[1]] },
  ringing: { ...base, devices: [{ ...phone, ringing: true, charging: true }] },
};
window.__TAURI__ = {
  core: {
    invoke: async (command) => {
      if (command === "state") return structuredClone(scenes[scene]);
      if (command === "ready" && scene === "settings") document.querySelector("#rail button:last-child").click();
      if (command === "notices") return notices;
      if (["playing", "board"].includes(command)) return [];
      return null;
    },
  },
  event: { listen: async () => () => {} },
};
