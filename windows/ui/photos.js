/** The pictures on the phone. Only what is on the screen is asked for. */
import { act, day, h, icon, iconButton, invoke, large, notice, size, time } from "./common.js";
import { T } from "./strings.js";

const SMALL = 256;
const LARGE = 1600;
/** How many pictures come at the same time. */
const LANES = 6;
const KEEP = 1200;

let phone = null;
let online = false;
let route = null;
let photos = [];
let count = 0;
let problem = null;
let loading = false;
let chosen = new Set();
/** Changes with every new start, so that late answers are thrown away. */
let round = 0;
let head = () => {};

/** Addresses of small pictures, the ones used last at the end. */
const pictures = new Map();
const waiting = [];
let busy = 0;

const box = () => document.getElementById("photos");

/** Called whenever something changed. `changed` draws the line on top anew. */
export function show(device, changed) {
  head = changed;
  const back = device?.online && !online;
  online = Boolean(device?.online);
  route = device?.route;
  if (device?.id === phone && !(back && (problem || !photos.length))) return;
  start(device?.id ?? null);
}

/** The person comes back to this page and may have changed something on the phone. */
export const again = () => problem && online && start(phone);

export const key = () => [phone, online, count, problem, chosen.size, loading];

function start(id) {
  phone = id;
  round++;
  photos = [];
  count = 0;
  problem = null;
  loading = false;
  chosen.clear();
  waiting.length = 0;
  for (const address of pictures.values()) URL.revokeObjectURL(address);
  pictures.clear();
  box().replaceChildren();
  if (id && online) more();
  else empty("offline");
}

function empty(word) {
  problem = word;
  const [title, hint] = T.photosNone[word] ?? T.photosNone.failed;
  box().replaceChildren(h("div.nothing", null, h("span.tile.big", null, icon("image", 32)), h("b", null, title), hint && h("p", null, hint)));
  head();
}

async function more() {
  if (loading || (photos.length && photos.length >= count)) return;
  loading = true;
  const mine = round;
  try {
    const answer = await invoke("photos", { phone, skip: photos.length });
    if (mine !== round) return;
    problem = null;
    count = answer.some.length ? answer.count : photos.length;
    const from = photos.length;
    photos.push(...answer.some);
    if (!photos.length) empty("none");
    else append(from);
  } catch (word) {
    if (mine !== round) return;
    if (photos.length) notice(word);
    else empty(word);
  } finally {
    if (mine === round) {
      loading = false;
      head();
    }
  }
}

function append(from) {
  let group = box().querySelector(".days:last-of-type .shots");
  let last = from ? day(photos[from - 1].time) : null;
  for (let at = from; at < photos.length; at++) {
    const today = day(photos[at].time);
    if (today !== last || !group) {
      group = h("div.shots");
      box().append(h("div.days", null, h("h3", null, today), group));
      last = today;
    }
    group.append(tile(at));
  }
}

function tile(at) {
  const photo = photos[at];
  const label = `${photo.name}, ${day(photo.time)} ${time(photo.time)}`;
  const node = h("div.shot", null,
    h("button.view", { "aria-label": label, title: photo.name, onclick: (event) => (event.ctrlKey || chosen.size ? choose(at, node) : enlarge(at)) },
      photo.video && h("span.length", null, icon("play-fill", 11), length(photo.length))),
    h("button.tick", { "aria-label": T.photosChoose(photo.name), "aria-pressed": "false", onclick: () => choose(at, node) }, icon("check", 14)));
  node.dataset.at = at;
  watcher.observe(node);
  return node;
}

const blank = (photo, side) => h("span.blank", null, icon(photo.video ? "film-strip" : "image", side));

const length = (seconds) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

function choose(at, node) {
  const { id } = photos[at];
  const on = !chosen.delete(id);
  if (on) chosen.add(id);
  node.querySelector(".tick").setAttribute("aria-pressed", String(on));
  box().classList.toggle("choosing", chosen.size > 0);
  head();
}

export function forget() {
  chosen.clear();
  box().classList.remove("choosing");
  for (const tick of box().querySelectorAll(".tick[aria-pressed=true]")) tick.setAttribute("aria-pressed", "false");
  head();
}

export function download() {
  const ids = [...chosen];
  forget();
  const bytes = photos.reduce((sum, one) => sum + (ids.includes(one.id) ? one.size : 0), 0);
  large(route, bytes, () => act("fetch_photos", { phone, ids }));
}

/** What stands on top: the name of the phone, or what to do with the chosen ones. */
export const top = (name) => chosen.size
  ? [iconButton("x", T.cancel, forget), h("b.name.grow", null, T.photosChosen(chosen.size)), h("button.button.accent", { onclick: download }, T.photosDownload)]
  : [h("div.two.grow", { "data-tauri-drag-region": true }, h("b.name", { "data-tauri-drag-region": true }, T.photos), h("span", { "data-tauri-drag-region": true }, count ? `${name}, ${T.photosCount(count)}` : name))];

// ---- Small pictures ----

const watcher = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    target.near = isIntersecting;
    if (!isIntersecting) {
      // Thousands of pictures would fill the memory.
      target.querySelector("img")?.remove();
      continue;
    }
    if (Number(target.dataset.at) > photos.length - 60) more();
    waiting.push(target);
  }
  next();
}, { root: box(), rootMargin: "600px 0px" });

function next() {
  while (busy < LANES && waiting.length) {
    // The newest wish first: that is where the person looks now.
    const node = waiting.pop();
    if (!node.near || !node.isConnected || node.querySelector("img")) continue;
    busy++;
    fill(node).finally(() => {
      busy--;
      next();
    });
  }
}

async function fill(node) {
  const mine = round;
  const { id } = photos[node.dataset.at];
  let address = pictures.get(id);
  if (!address) {
    try {
      address = await picture(id, SMALL);
    } catch {
      // A broken file, or a kind that the phone cannot draw.
      if (node.isConnected && !node.querySelector(".blank")) node.querySelector(".view").prepend(blank(photos[node.dataset.at], 26));
      return;
    }
    if (mine !== round) return URL.revokeObjectURL(address);
  }
  pictures.delete(id);
  pictures.set(id, address);
  if (pictures.size > KEEP) {
    const [oldest, old] = pictures.entries().next().value;
    pictures.delete(oldest);
    URL.revokeObjectURL(old);
  }
  if (node.near && !node.querySelector("img")) node.querySelector(".view").prepend(h("img", { src: address, alt: "", draggable: "false" }));
}

async function picture(id, side) {
  const bytes = await invoke("photo", { phone, id, side });
  return URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
}

// ---- One picture, large ----

function enlarge(at) {
  const stage = h("div.stage");
  const words = h("div.two.grow");
  let shown;
  let address;
  const step = (by) => at + by >= 0 && at + by < photos.length && draw(at + by);
  const dialog = h("dialog.photo", {
    "aria-label": T.photos,
    onclose: () => {
      if (address) URL.revokeObjectURL(address);
      shown = null;
      dialog.remove();
    },
    onkeydown: (event) => {
      if (event.key === "ArrowLeft") step(-1);
      if (event.key === "ArrowRight") step(1);
    },
    onclick: (event) => (event.target === dialog || event.target === stage) && dialog.close(),
  }, h("header", null, words,
    h("button.button.accent", { onclick: () => {
      const { id, size } = photos[at];
      large(route, size, () => act("fetch_photos", { phone, ids: [id] }));
    } }, T.photosDownload),
    iconButton("x", T.close, () => dialog.close())),
  h("div.around", null, iconButton("caret-left", T.photosBefore, () => step(-1)), stage, iconButton("caret-right", T.photosAfter, () => step(1))));

  async function draw(next) {
    at = next;
    const photo = photos[at];
    shown = photo.id;
    words.replaceChildren(h("b", null, photo.name), h("span", null, `${day(photo.time)} ${time(photo.time)}, ${size(photo.size)}${photo.video ? `, ${T.photosVideo}` : ""}`));
    const small = pictures.get(photo.id);
    stage.replaceChildren(...(small ? [h("img.soft", { src: small, alt: "" })] : []));
    if (at > photos.length - 5) more();
    try {
      const fresh = await picture(photo.id, LARGE);
      if (shown !== photo.id) return URL.revokeObjectURL(fresh);
      if (address) URL.revokeObjectURL(address);
      address = fresh;
      stage.replaceChildren(h("img", { src: address, alt: photo.name }));
    } catch {
      if (shown === photo.id && !small) stage.replaceChildren(blank(photo, 48));
    }
  }
  document.body.append(dialog);
  dialog.showModal();
  draw(at);
}
