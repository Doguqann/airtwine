import { ICONS } from "./icons.js";
import { LANG, T } from "./strings.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
export { invoke, listen };

/** h("div.row", { onclick }, child, "text"): text is always text, never markup. */
export function h(what, props, ...children) {
  const [tag, ...classes] = what.split(".");
  const node = document.createElement(tag || "div");
  if (classes.length) node.className = classes.join(" ");
  if (tag === "button") node.type = "button";
  for (const [name, value] of Object.entries(props ?? {})) {
    if (value == null || value === false) continue;
    if (name.startsWith("on")) node[name] = value;
    else node.setAttribute(name, value === true ? "" : value);
  }
  node.append(...children.flat().filter((child) => child != null && child !== false));
  return node;
}

export function icon(name, size = 20) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 256 256");
  svg.setAttribute("width", size);
  svg.setAttribute("height", size);
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}

export const iconButton = (name, label, onclick, props) =>
  h("button.icon", { title: label, "aria-label": label, onclick, ...props }, icon(name));

const number = new Intl.NumberFormat(LANG, { maximumFractionDigits: 1 });
export function size(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (bytes >= 1000 && unit < units.length - 1) {
    bytes /= 1024;
    unit++;
  }
  return `${number.format(unit < 2 || bytes >= 100 ? Math.round(bytes) : bytes)} ${units[unit]}`;
}

const clock = new Intl.DateTimeFormat(LANG, { hour: "2-digit", minute: "2-digit" });
export const time = (ms) => clock.format(ms);
const date = new Intl.DateTimeFormat(LANG, { day: "numeric", month: "long" });
export function day(ms) {
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 864e5);
  return days === 0 ? T.today : days === 1 ? T.yesterday : date.format(ms);
}

/** "Same network, battery 64%, charging" */
export function status(device) {
  if (!device.online) return T.offline;
  const parts = [device.route ? T[device.route] : T.online];
  if (device.battery != null) parts.push(T.battery(device.battery));
  if (device.hot) parts.push(T.hot);
  else if (device.charging) parts.push(T.charging);
  if (device.listens) parts.push(T.listens);
  return parts.join(", ");
}

const LARGE = 25 * 1024 * 1024;

/** Asks before something large comes over the internet, because that may be mobile data of the phone. */
export function large(route, bytes, go) {
  if (route === "local" || bytes < LARGE) return go();
  const button = (label, accent, onclick) => h(accent ? "button.button.accent" : "button.button", { onclick }, label);
  const dialog = h("dialog", { onclose: () => dialog.remove(), onclick: (event) => event.target === dialog && dialog.close() }, h("div", null,
    h("h2", null, T.largeTitle(size(bytes))), h("p", null, T.largeHint),
    h("div.buttons", null, button(T.cancel, false, () => dialog.close()), button(T.photosDownload, true, () => { dialog.close(); go(); }))));
  document.body.append(dialog);
  dialog.showModal();
}

const TYPES = {
  image: "jpg jpeg png gif webp heic heif bmp svg avif",
  "film-strip": "mp4 mkv mov avi webm 3gp",
  "music-notes": "mp3 m4a ogg opus flac wav aac",
  "file-pdf": "pdf",
  "file-doc": "doc docx odt rtf txt md",
  "file-xls": "xls xlsx ods csv",
  "file-ppt": "ppt pptx odp",
  "file-zip": "zip rar 7z tar gz",
};
export function fileIcon(name) {
  const extension = name.split(".").pop().toLowerCase();
  return Object.keys(TYPES).find((type) => TYPES[type].split(" ").includes(extension)) ?? "file";
}

/** Whose picture it is, or the bell. */
export const face = (n) => h("span.tile", null, n.picture ? h("img", { src: n.picture, alt: "" }) : icon("bell", 22));

/** The newest line, with the name in front if the title does not already say it. */
export function gist(n) {
  const last = n.lines.at(-1);
  if (!last) return n.text || n.app;
  return last.who === n.title ? last.text : `${last.who || T.you}: ${last.text}`;
}

export const isOver =  (item) => !["waiting", "needs-consent", "running"].includes(item.state);

const speeds = new Map();
/** Bytes per second, smoothed over the last reports. */
function speed(item) {
  const now = performance.now();
  const last = speeds.get(item.id);
  if (!last || item.done < last.done) {
    speeds.set(item.id, { at: now, done: item.done, rate: 0 });
    return 0;
  }
  if (now - last.at > 150 && item.done > last.done) {
    const rate = ((item.done - last.done) * 1000) / (now - last.at);
    speeds.set(item.id, { at: now, done: item.done, rate: last.rate ? last.rate * 0.7 + rate * 0.3 : rate });
  }
  return speeds.get(item.id).rate;
}

export function fileStatus(item, online) {
  switch (item.state) {
    case "finished": return size(item.size);
    case "running": {
      const rate = speed(item);
      return T.running(size(item.done), size(item.size), rate && size(rate));
    }
    case "waiting":
      if (online) return T.waiting;
      return item.done ? T.paused(size(item.done), size(item.size)) : T.waitingAway(size(item.size));
    case "needs-consent": return T.consent(size(item.size));
    case "not-saved": return T[item.incoming ? "not-saved-in" : "not-saved-out"];
    default: return T[item.state];
  }
}

let hide;
export function notice(word) {
  if (word === "ok" || !T.notices[word]) return;
  let box = document.querySelector(".notice");
  if (!box) document.body.append((box = h("div.notice", { role: "status" })));
  box.textContent = T.notices[word];
  box.classList.add("on");
  clearTimeout(hide);
  hide = setTimeout(() => box.classList.remove("on"), 2800);
}

/** Runs a command and tells the person how it went. */
export async function act(command, args) {
  try {
    const word = await invoke(command, args);
    if (word) notice(word);
    return true;
  } catch (word) {
    notice(typeof word === "string" ? word : "failed");
    return false;
  }
}

const span = (ms) => {
  const s = Math.floor(ms / 1000);
  const two = (n) => String(n).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
};

/** A slider whose filled part has a colour. `onpick` hears where it was let go. */
function slider(label, max, value, onpick) {
  const input = h("input.slide", { type: "range", min: 0, max, value, "aria-label": label });
  const paint = () => input.style.setProperty("--at", `${(100 * input.value) / Math.max(max, 1)}%`);
  input.set = (now) => {
    if (input.held) return;
    input.value = now;
    paint();
  };
  input.oninput = () => {
    input.held = true;
    paint();
    input.onmove?.(Number(input.value));
  };
  input.onchange = () => {
    input.held = false;
    onpick(Number(input.value));
  };
  paint();
  return input;
}

/** What plays on a phone, in `box`. `resized` is called when it appears or goes. */
export function music(box, resized) {
  let all = [];
  let device;
  let at = 0;
  let chosen;
  let last;
  let tick;
  const place = (p) => Math.min(p.position + (p.playing ? performance.now() - at : 0), p.duration || Infinity);
  const media = () => all.find((one) => one.device === device);

  function show() {
    const players = media()?.players ?? [];
    const p = players.find((one) => one.id === chosen) ?? players[0];
    const { position, ...rest } = p ?? {};
    const key = JSON.stringify([device, rest, players.map((one) => one.app), media()?.volume]);
    if (key === last) return tick?.();
    // Somebody holds a slider: the news can wait.
    if ([...box.querySelectorAll(".slide")].some((one) => one.held)) return;
    last = key;
    const was = box.childElementCount;
    box.hidden = !p;
    box.replaceChildren(...(p ? build(p, players) : []));
    if (box.childElementCount !== was) resized?.();
  }

  function build(p, players) {
    const id = device;
    const ask = (action, value = 0) => act("media_command", { id, player: p.id, action, value });
    const button = (name, label, action, able) => iconButton(name, label, () => ask(action), { disabled: !able });
    const now = h("time");
    const line = p.can_seek && slider(T.position, p.duration, 0, (value) => ask("seek", value));
    if (line) line.onmove = (value) => (now.textContent = span(value));
    tick = () => {
      const current = media()?.players.find((one) => one.id === p.id);
      if (!current || (line && line.held)) return;
      now.textContent = span(place(current));
      if (line) line.set(place(current));
    };
    tick();
    const volume = media().volume;
    return [
      players.length > 1 && h("div.apps", null, players.map((one) =>
        h("button", { "aria-pressed": String(one === p), onclick: () => { chosen = one.id; show(); } }, one.app))),
      h("div.now", null,
        h("span.tile", null, p.cover ? h("img", { src: p.cover, alt: "" }) : icon("music-notes", 22)),
        h("span.two.grow", null, h("b", { title: p.title }, p.title || p.app), h("span", null, p.artist || p.app)),
        button("skip-back-fill", T.previous, "previous", p.can_previous),
        iconButton(p.playing ? "pause-fill" : "play-fill", p.playing ? T.pause : T.play, () => ask(p.playing ? "pause" : "play"), { class: "icon filled" }),
        button("skip-forward-fill", T.next, "next", p.can_next)),
      h("div.now.low", null,
        p.duration > 0 && h("span.track", null, now, line || h("span.grow"), h("time", null, span(p.duration))),
        volume != null && h("span.sound", { title: T.volume }, icon("speaker-high", 18), slider(T.volume, 100, volume, (value) => ask("volume", value)))),
    ].filter(Boolean);
  }

  setInterval(() => {
    if (!box.hidden && media()?.players.some((p) => p.playing)) tick?.();
  }, 1000);
  const take = (now) => {
    all = now;
    at = performance.now();
    show();
  };
  listen("playing", (event) => take(event.payload));
  invoke("playing").then(take);
  return (id) => {
    if (id !== device) chosen = null;
    device = id;
    show();
  };
}

/** The name of a web site, and where on it. A phone may send an address that cannot be made readable. */
export function address(link) {
  if (!URL.canParse(link)) return [link, ""];
  const { hostname, pathname, search } = new URL(link);
  let rest = pathname + search;
  try {
    rest = decodeURI(rest);
  } catch {
    // Not UTF-8. Then it stays as it came.
  }
  return [hostname.replace(/^www\./, ""), rest === "/" ? "" : rest];
}

/** Shows the page only when it has something on it, so nothing flashes. */
export async function start(render, height) {
  listen("notice", (event) => notice(event.payload));
  const show = (state) => {
    document.documentElement.dataset.theme = state.theme;
    render(state);
  };
  await listen("state", (event) => show(event.payload));
  show(await invoke("state"));
  await document.fonts.ready;
  await invoke("ready", { height: height?.() });
}
