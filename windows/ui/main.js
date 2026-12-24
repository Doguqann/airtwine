import { act, address, day, face, fileIcon, fileStatus, gist, h, icon, iconButton, invoke, isOver, listen, music, notice, start, status, time } from "./common.js";
import { grid, key as boardKey, load as loadBoard, pageHead, pageList } from "./buttons.js";
import * as files from "./files.js";
import * as photos from "./photos.js";
import * as shelf from "./shelf.js";
import * as texts from "./texts.js";
import { T } from "./strings.js";

const $ = (id) => document.getElementById(id);
let state;
let view = "device";
let current = null;
let dialog = null;
let alerts = [];
let alert = null;

const drag = { "data-tauri-drag-region": true };
const device = () => state.devices.find((d) => d.id === current);

function go(next, id = current) {
  if (view === "add" && next !== "add") invoke("pair_stop");
  if (view === "notices" && next !== "notices") invoke("open_notice", { id: (alert = null) });
  if (next === "add" && view !== "add") invoke("pair_start").catch(() => {});
  if (next === "texts") texts.again();
  if (next === "photos") photos.again();
  if (next === "files") files.again();
  if (next === "shelf") shelf.again();
  if ((next === "shelf") !== (view === "shelf")) invoke("look_at_shelf", { on: next === "shelf" });
  view = next;
  if (id !== current) {
    current = id;
    invoke("select", { id });
    shown.clear();
    $("write").value = "";
    fit();
  }
  render(state);
  if (next === "device") $("write").focus();
  if (next === "shelf") $("shelf-write").focus();
}

function goAlert(id) {
  alert = id;
  $("reply").value = "";
  fitReply();
  invoke("open_notice", { id });
  go("notices");
  if (id) $("reply").focus();
}

function render(next) {
  const first = !state;
  const before = new Set(state?.devices.map((d) => d.id));
  state = next;
  const fresh = state.devices.find((d) => !before.has(d.id));
  // A device that was just added opens by itself, a deleted one gives way to the next.
  if (!first && fresh && view === "add") return go("device", fresh.id);
  if (!device()) {
    current = state.devices[0]?.id ?? null;
    if (current) invoke("select", { id: current });
    if (!first) shown.clear();
  }
  if (!current && view === "device") return go("add");
  if (view === "add" && state.ready && !state.pairing) invoke("pair_start").catch(() => {});

  document.body.dataset.view = view;
  rail();
  list();
  if (view === "device") talk();
  if (view === "notices") letters();
  if (view === "add") add();
  if (view === "settings") settings();
  if (view === "buttons") {
    put("page", ["page", boardKey()], () => pageHead(open));
    put("grid", boardKey(), () => grid(open));
  }
  if (view === "texts") {
    texts.show(device(), sms);
    sms();
  }
  if (view === "photos") {
    photos.show(device(), shots);
    shots();
  }
  if (view === "files") {
    files.show(device(), where);
    where();
  }
  if (view === "shelf") {
    shelf.show(state.devices.find((d) => d.online), inBox);
    inBox();
  }
  controls();
  ringing();
  askControl();
  showSought();
}

function sms() {
  put("texts-head", texts.key(), () => texts.top(drag));
  $("texts-write").hidden = !texts.canWrite();
  fitSms();
}

const where = () => put("files-head", ["files", files.key(), device()?.name], () => files.top(device()?.name ?? "", drag));
const inBox = () => put("shelf-head", ["shelf"], () => shelf.top(drag));
const shots = () => put("shots-head", ["photos", photos.key(), device()?.name], () => photos.top(device()?.name ?? ""));

/** Replaces what is inside only if it really differs, so focus and hover survive. */
const seen = new Map();
function put(id, key, build) {
  const text = JSON.stringify(key);
  if (seen.get(id) === text) return;
  seen.set(id, text);
  $(id).replaceChildren(...[build()].flat());
}

function rail() {
  const entry = (name, label, on, target) =>
    h("button", { title: label, "aria-label": label, "aria-current": on && "page", onclick: target }, icon(on ? `${name}-fill` : name, 22));
  const unread = alerts.some((n) => n.unread);
  const left = focusLeft();
  put("rail", [view, unread, state.choices.history, left], () => [
    entry("device-mobile", T.devices, view === "device" || view === "add", () => go(state.devices.length ? "device" : "add")),
    withDot(entry("bell", T.alerts, view === "notices", () => goAlert(null)), unread),
    entry("chat-circle-text", T.texts, view === "texts", () => go("texts")),
    entry("image", T.photos, view === "photos", () => go("photos")),
    entry("folder", T.files, view === "files", () => go("files")),
    entry("tray", T.shelf, view === "shelf", () => go("shelf")),
    entry("squares-four", T.buttons, view === "buttons", () => go("buttons")),
    h("div.grow", drag),
    withFocus(entry("timer", left ? T.focusLeft(left) : T.focus, false, askFocus), left),
    state.choices.history && entry("clock-counter-clockwise", T.history, false, () => invoke("open_history")),
    entry("gear-six", T.settings, view === "settings", () => go("settings")),
  ].filter(Boolean));
}

/** The minutes on the button. */
const withFocus = (button, left) => {
  if (left) button.replaceChildren(h("b.left", null, String(left)));
  return button;
};
const focusLeft = () => state.focus_until ? Math.max(1, Math.ceil((state.focus_until - Date.now()) / 60000)) : 0;
setInterval(() => state?.focus_until && rail(), 5000);

function askFocus() {
  const left = focusLeft();
  const choice = (minutes, label, accent) =>
    h(accent ? "button.button.accent" : "button.button", { onclick: () => { dialog.close(); act("focus", { minutes }); } }, label);
  open(h("h2", null, left ? T.focusLeft(left) : T.focus), h("p", null, T.focusHint),
    h("div.buttons", null, left ? choice(0, T.focusEnd, true) : [25, 45, 90].map((n) => choice(n, T.minutes(n)))));
}

const withDot = (button, on) => (button.classList.toggle("dot", on), button);

function list() {
  if (view === "notices") return alertList();
  if (view === "texts") return put("list", ["texts"], () => texts.aside(drag));
  if (view === "buttons") return put("list", ["buttons", boardKey()], () => pageList(open));
  put("list", [state.devices, current, view], () => [
    h("header", drag, h("h1", drag, T.devices), iconButton("plus", T.add, () => go("add"), { class: "icon filled" })),
    h("div.rows", null, state.devices.map((d) =>
      h("button.row", { "aria-current": ["device", "photos", "files"].includes(view) && d.id === current && "true", onclick: () => go(["photos", "files"].includes(view) ? view : "device", d.id) },
        h("span.tile", null, icon(d.phone ? "device-mobile" : "laptop", 24)),
        h("span.two", null,
          h("b", null, d.name),
          h("span", null, d.online ? (d.battery == null ? T.online : `${T.online}, ${T.battery(d.battery)}`) : T.offline))))),
  ]);
}

function controls() {
  const button = (name, label, action) => iconButton(name, label, () => invoke("window_action", { action }));
  const big = innerWidth >= screen.availWidth && innerHeight >= screen.availHeight;
  put("controls", [big], () => [
    button("minus", T.minimize, "minimize"),
    button(big ? "copy-simple" : "square", big ? T.restore : T.maximize, "maximize"),
    button("x", T.close, "close"),
  ]);
}

// ---- Notifications ----


function alertList() {
  put("list", ["notices", alerts, alert], () => [
    h("header", drag, h("h1", drag, T.alerts)),
    h("div.rows", null, alerts.map((n) =>
      h("button.row", { "aria-current": n.id === alert && "true", onclick: () => goAlert(n.id) }, face(n),
        h("span.two", null, h("b", null, n.title), h("span", null, gist(n))),
        h("span.side", null, h("time", null, stamp(n.time)), n.muted && h("span.faint", { title: T.mute }, icon("bell-slash", 16)), n.unread > 0 && h("span.count", null, n.unread > 99 ? "99+" : String(n.unread)))))),
  ]);
}

const stamp = (ms) => (day(ms) === T.today ? time(ms) : day(ms));

function letters() {
  const n = alerts.find((one) => one.id === alert);
  const phone = n && state.devices.find((d) => d.id === n.device);
  put("about", [n?.picture, n?.title, n?.app, n?.gone, n?.muted], () => n ? [
    face(n), h("div.two.grow", drag, h("b.name", drag, n.title), h("span", drag, n.app)),
    n.muted
      ? iconButton("bell-slash-fill", T.unmute, () => act("unmute", { id: n.id }), { class: "icon on" })
      : iconButton("bell-slash", T.mute, () => askMute(n)),
    !n.gone && iconButton("trash", T.dismiss, () => act("dismiss_notice", { id: n.id }).then((ok) => ok && goAlert(null))),
  ].filter(Boolean) : h("div.grow", drag));
  put("none", [alerts.length > 0], () => alerts.length ? [h("b", null, T.pickAlert)] : [h("b", null, T.noAlerts), h("p", null, T.noAlertsHint)]);
  $("none").hidden = Boolean(n);
  put("letters", [n?.id, n?.lines, n?.text, n?.gone, n?.can_reply], () => {
    if (!n) return [];
    const lines = n.lines.length ? n.lines : [{ who: n.title, text: n.text, time: n.time }];
    const nodes = [];
    let last;
    let who;
    for (const line of lines) {
      const today = day(line.time);
      if (today !== last) nodes.push(h("div.day", null, today));
      const named = line.who && line.who !== n.title && (line.who !== who || today !== last);
      nodes.push(h(`div.item${line.who ? "" : ".own"}`, null,
        h("div.bubble.words", null, named && h("span.who", null, line.who), line.text, h("time", null, time(line.time)))));
      last = today;
      who = line.who;
    }
    if (n.gone) nodes.push(h("div.day", null, T.alertGone));
    return nodes;
  });
  const box = $("letters");
  if (n && box.dataset.of !== `${n.id} ${n.lines.length}`) {
    box.dataset.of = `${n.id} ${n.lines.length}`;
    box.scrollTop = box.scrollHeight;
  }
  $("answer").hidden = !n?.can_reply;
  $("reply").disabled = !phone?.online;
  $("reply").placeholder = phone?.online ? T.reply : T.offline;
  fitReply();
}

function askMute(n) {
  let kind = "person";
  const pick = h("section.pick", { role: "group" }, [["person", T.mutePerson], ["app", T.muteApp(n.app)]].map(([value, label]) =>
    h("button", { "aria-pressed": String(value === kind), onclick: (event) => {
      kind = value;
      for (const button of pick.children) button.setAttribute("aria-pressed", String(button === event.currentTarget));
    } }, label)));
  const choice = (howLong, label) => h("button.button", { onclick: () => { dialog.close(); act("mute", { id: n.id, kind, howLong }); } }, label);
  open(h("h2", null, T.muteTitle(n.title)), h("p", null, T.muteHint), pick,
    h("div.buttons", null, choice("hour", T.muteHour), choice("today", T.muteToday), choice("always", T.muteAlways)));
}

function open(...inside) {
  dialog = h("dialog", { onclose: (event) => event.target.remove(), onclick: (event) => event.target === dialog && !dialog.classList.contains("big") && dialog.close() }, h("div", null, inside));
  document.body.append(dialog);
  dialog.showModal();
  return dialog;
}

/** Who calls the phone. */
function ringing() {
  const { call } = state;
  $("call").hidden = !call;
  put("call", [call], () => call ? [
    h("span.tile", null, icon("phone-call", 22)),
    h("div.two.grow", null, h("b", null, call.who), h("span", null, [call.app, call.phone].filter(Boolean).join(", "))),
    call.can_answer && h("button.button", { onclick: () => act("answer_call", { accept: false }) }, icon("phone-disconnect-fill", 18), T.refuse),
    call.can_answer && h("button.button.accent", { title: T.answerHint, onclick: () => act("answer_call", { accept: true }) }, icon("phone-fill", 18), T.answer),
  ].filter(Boolean) : []);
}

/** A phone looks for this computer, which rings until someone says so here. */
let sought = null;
function showSought() {
  if (!state.sought_by) {
    if (sought?.open) sought.close();
    sought = null;
  }
  if (!state.sought_by || sought) return;
  // That question is not answered by this. It comes back afterwards.
  if (asking) asking.later = true;
  dialog?.close();
  sought = open(h("h2", null, T.soughtTitle), h("p", null, T.soughtBy(state.sought_by)),
    h("div.buttons", null, h("button.button.accent", { onclick: () => dialog.close() }, T.soughtFound)));
  sought.addEventListener("close", () => {
    sought = null;
    if (state.sought_by) invoke("found");
  });
}

/** A phone wants to be mouse and keyboard. Closing the question is a no. */
let asking = null;
function askControl() {
  const d = state.devices.find((one) => one.wants_control);
  if (!d) {
    if (asking?.open) asking.close();
    asking = null;
  }
  if (!d || asking || sought || state.sought_by) return;
  dialog?.close();
  let yes = false;
  asking = open(h("h2", null, T.controlTitle(d.name)), h("p", null, T.controlAsk),
    h("div.buttons", null,
      h("button.button", { onclick: () => dialog.close() }, T.controlNo),
      h("button.button.accent", { onclick: () => { yes = true; dialog.close(); } }, T.controlYes)));
  asking.addEventListener("close", ({ target }) => {
    asking = null;
    if (target.later) return;
    // Not when it closed because the answer came from the settings.
    if (state.devices.some((one) => one.id === d.id && one.wants_control)) invoke("allow_control", { id: d.id, yes });
  });
}

function onAlerts({ all, clicked }) {
  alerts = all;
  if (alert && !alerts.some((n) => n.id === alert)) alert = null;
  if (clicked && clicked !== alert && alerts.some((n) => n.id === clicked)) return goAlert(clicked);
  if (state) render(state);
}

// ---- One device ----

function talk() {
  const d = device();
  put("head", [d], () => [
    h("div.two.grow", drag, h("b.name", drag, d.name), h("span", drag, status(d))),
    iconButton(d.ringing ? "bell-ringing-fill" : "bell-ringing", d.ringing ? T.ringStopTip : T.ringTip,
      () => act("ring", { id: d.id, on: !d.ringing }), { class: d.ringing ? "icon on" : "icon", disabled: !d.online }),
    iconButton("clipboard-text", T.clipboardTip, () => act("send_clipboard", { id: d.id })),
    iconButton("trash", T.forget, () => ask(d)),
  ]);
  $("away").hidden = d.online || !state.ready;
  playing(d.id);
  stream(d);
}

const playing = music($("music"));

/** Item id to what is on the screen for it. */
const shown = new Map();
function stream(d) {
  const box = $("stream");
  const items = state.items.filter((item) => item.device === d.id);
  $("empty").hidden = items.length > 0;
  const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
  const nodes = [];
  let last;
  for (const item of items) {
    const today = day(item.time);
    if (today !== last) nodes.push(keep(`day ${today}`, today, () => h("div.day", null, today)));
    last = today;
    nodes.push(keep(item.id, JSON.stringify([item, d.online]), () => bubble(item, d)));
  }
  const wanted = new Set(nodes);
  for (const [id, old] of shown) if (!wanted.has(old.node)) shown.delete(id);
  for (const node of [...box.children]) if (!wanted.has(node)) node.remove();
  nodes.forEach((node, at) => {
    if (box.children[at] !== node) box.insertBefore(node, box.children[at] ?? null);
  });
  if (atEnd) box.scrollTop = box.scrollHeight;
}

function keep(id, key, build) {
  const old = shown.get(id);
  if (old?.key === key) return old.node;
  const node = build();
  if (old) old.node.replaceWith(node);
  shown.set(id, { key, node });
  return node;
}

function bubble(item, d) {
  const stamp = h("time", null, time(item.time));
  const run = (command, args) => () => act(command, { item: item.id, ...args });
  const remove = iconButton("trash", T.remove, run("remove_item"));
  const copy = iconButton("copy", T.copy, run("copy_item"));
  let body;
  let tools = [];
  if (item.kind === "text") {
    body = h("div.bubble.words", null, item.text, stamp);
    tools = [copy, remove];
  } else if (item.kind === "link") {
    const [site, rest] = address(item.url);
    body = h("button.bubble.file", { onclick: run("open_item", { folder: false }), title: item.url },
      h("span.tile", null, icon("link-simple", 22)),
      h("span.two", null, h("b", null, site), rest && h("span", null, rest)), stamp);
    tools = [copy, remove];
  } else {
    const done = item.state === "finished";
    const openable = item.path && (done || !item.incoming);
    const inside = [
      h("span.tile", null, icon(fileIcon(item.name), 24)),
      h("span.two", null, h("b", { title: item.name }, item.name), h("span", null, fileStatus(item, d.online))),
      !isOver(item) ? iconButton("x", T.cancel, run("cancel")) : stamp,
    ];
    body = openable && done
      ? h("button.bubble.file", { onclick: run("open_item", { folder: false }), title: T.openFile }, inside)
      : h("div.bubble.file", null, inside);
    if (["running", "waiting"].includes(item.state) && item.done) {
      body.append(h("span.bar", null, h("i", { style: `width:${(100 * item.done) / Math.max(item.size, 1)}%` })));
    }
    if (item.state === "needs-consent") {
      body.append(h("span.choice", null, h("button.button.accent", { onclick: run("allow_relay") }, T.consentYes)));
    }
    // Names that the phone gives to scanned documents, in both languages.
    if (openable && done && /^(Belge|Scan) \d{4}-\d\d-\d\d \d\d\.\d\d.*\.pdf$/.test(item.name) && !/\((yazı|text)/.test(item.name)) {
      tools.push(iconButton("text-t", T.typeOut, () => { notice("typing"); act("type_out", { item: item.id }); }));
    }
    if (openable) tools.push(iconButton("folder-open", T.openFolder, run("open_item", { folder: true })));
    if (isOver(item)) tools.push(remove);
  }
  return h(`div.item${item.incoming ? "" : ".own"}`, null, body, h("div.tools", null, tools));
}

function ask(d) {
  open(h("h2", null, T.forgetTitle(d.name)), h("p", null, T.forgetHint),
    h("div.buttons", null,
      h("button.button", { onclick: () => dialog.close() }, T.cancel),
      h("button.button.accent", { onclick: () => { dialog.close(); act("forget", { id: d.id }); } }, T.forgetYes)));
}

// ---- Adding a phone ----

let ticking;
function add() {
  const p = state.pairing;
  put("add", [p?.code, p?.asked, state.ready], () => {
    if (p?.asked) {
      const answer = (yes) => () => invoke("pair_answer", { id: p.asked.id, yes });
      return h("div.ask", null,
        h("span.tile.big", null, icon("device-mobile", 34)),
        h("h2", null, T.askTitle(p.asked.name)),
        h("div.code", null, h("span", null, p.asked.code.slice(0, 3)), h("span", null, p.asked.code.slice(3))),
        h("p", null, T.askHint),
        h("div.buttons", null, h("button.button", { onclick: answer(false) }, T.askNo), h("button.button.accent", { onclick: answer(true) }, T.askYes)));
    }
    return h("div.scan", null,
      h("div.qr", null, p ? qr(p.qr) : h("span", null, state.ready ? T.pairWaiting : T.starting)),
      h("div", null, h("h2", null, T.pairTitle), h("ol", null, T.pairSteps.map((step) => h("li", null, step))),
        h("button.button", { disabled: !p, onclick: () => navigator.clipboard.writeText(p.code).then(() => notice("copied")) }, icon("copy", 18), T.pairCopy)));
  });
  clearTimeout(ticking);
  // An old code is useless, so a new one takes its place while the page is open.
  if (p && !p.asked) ticking = setTimeout(() => view === "add" && invoke("pair_start").catch(() => {}), Math.max(p.until - Date.now() - 1000, 0));
}

function qr({ size, path }) {
  const svg = icon("x");
  svg.setAttribute("viewBox", `0 0 ${size} ${size}`);
  svg.setAttribute("shape-rendering", "crispEdges");
  svg.removeAttribute("width");
  svg.removeAttribute("height");
  svg.firstChild.setAttribute("d", path);
  return svg;
}

// ---- Settings ----

function settings() {
  const { name, autostart, downloads, shared, theme, version, choices: c, explorer } = state;
  const phones = state.devices.filter((d) => d.phone).map(({ id, name, controls }) => ({ id, name, controls }));
  put("settings", [name, autostart, downloads, shared, theme, c, explorer, phones], () => {
    const line = (title, hint, control) => h("div.line", null, h("div.two.grow", null, h("b", null, title), hint && h("span", { title: hint }, hint)), control);
    const input = h("input", { value: name, maxlength: 64, spellcheck: "false", "aria-label": T.pcName });
    input.onchange = () => input.value.trim() ? invoke("rename", { name: input.value }) : (input.value = name);
    input.onkeydown = (event) => event.key === "Enter" && input.blur();
    const toggle = (title, hint, on, flip) =>
      line(title, hint, h("button.switch", { role: "switch", "aria-checked": String(on), "aria-label": title, onclick: () => flip(!on) }));
    const choose = (field, value) => act("choose", { name: field, value });
    const choice = (field, title, hint) => toggle(title, hint, c[field], (on) => choose(field, on));
    const clock = (label, field) => {
      const two = (n) => String(n).padStart(2, "0");
      const box = h("input.clock", { type: "time", value: `${two(Math.floor(c.night[field] / 60))}:${two(c.night[field] % 60)}`, "aria-label": label });
      box.onchange = () => {
        const [hours, minutes] = box.value.split(":").map(Number);
        if (box.value) choose("night", { ...c.night, [field]: hours * 60 + minutes });
      };
      return box;
    };
    const word = h("input", { placeholder: T.wordAdd, maxlength: 60, spellcheck: "false", "aria-label": T.words });
    word.onkeydown = (event) => event.key === "Enter" && word.value.trim() && invoke("mute_word", { word: word.value });
    const mutes = c.mutes.filter((mute) => !mute.until || mute.until > Date.now());
    return [
      h("h3", null, T.thisPc),
      h("section", null,
        line(T.pcName, T.pcNameHint, input),
        toggle(T.autostart, T.autostartHint, autostart, (on) => act("set_autostart", { on })),
        toggle(T.explorer, T.explorerHint, explorer, (on) => act("set_explorer", { on })),
        line(T.downloads, downloads, h("button.button", { onclick: () => invoke("pick_downloads") }, T.change))),
      phones.length > 0 && h("h3", null, T.controlHead),
      phones.length > 0 && h("section", null, phones.map((d) =>
        toggle(d.name, T.controlHint, d.controls, (yes) => act("allow_control", { id: d.id, yes })))),
      h("h3", null, T.sharedHead),
      h("section", null,
        shared.map(([name, folder]) => line(name, folder, iconButton("trash", T.sharedRemove, () => invoke("remove_shared", { folder })))),
        line(T.sharedAdd, T.sharedHint, h("button.button", { onclick: () => invoke("add_shared") }, T.sharedPick))),
      h("h3", null, T.clipHead),
      h("section", null,
        choice("clipboard_auto", T.autoCopy, T.autoCopyHint),
        choice("history", T.keepHistory, T.keepHistoryHint),
        c.history && line(T.keys, null, h("div.pick", { role: "group", "aria-label": T.keys }, [["ctrl-alt-v", "Ctrl+Alt+V"], ["win-alt-v", "Win+Alt+V"], ["none", T.keysNone]].map(([value, label]) =>
          h("button", { "aria-pressed": String(value === c.history_keys), onclick: () => choose("history_keys", value) }, label)))),
        c.history && line(T.clear, T.cleared, h("button.button", { onclick: () => act("clear_clips") }, T.forgetYes))),
      h("h3", null, T.quietHead),
      h("section", null,
        choice("quiet_full_screen", T.quietFull, T.quietFullHint),
        toggle(T.night, T.nightHint, c.night.on, (on) => choose("night", { ...c.night, on })),
        c.night.on && line(`${T.nightFrom} / ${T.nightTo}`, null, h("div.buttons", null, clock(T.nightFrom, "from"), clock(T.nightTo, "to"))),
        line(T.words, T.wordsHint, word),
        mutes.map((mute) => line(mute.name, mute.until ? T.until(stamp(mute.until) === time(mute.until) ? time(mute.until) : `${day(mute.until)} ${time(mute.until)}`) : T.forever,
          iconButton("trash", T.unmute, () => invoke("remove_mute", { mute }))))),
      h("h3", null, T.mediaHead),
      h("section", null, choice("share_media", T.shareMedia, T.shareMediaHint), choice("pause_for_calls", T.callPause, T.callPauseHint)),
      h("h3", null, T.batteryHead),
      h("section", null, choice("battery_alerts", T.batteryAlerts, T.batteryAlertsHint), c.battery_alerts && choice("battery_high", T.batteryHigh, T.batteryHighHint)),
      h("h3", null, T.look),
      h("section.pick", { role: "group", "aria-label": T.look }, ["dark", "light", "system"].map((t) =>
        h("button", { "aria-pressed": String(t === theme), onclick: () => invoke("set_theme", { theme: t }) }, T[t]))),
      h("h3", null, T.language),
      h("section.pick", { role: "group", "aria-label": T.language }, [["system", T.system], ["turkish", "Türkçe"], ["english", "English"]].map(([value, label]) =>
        h("button", { "aria-pressed": String(value === state.language), onclick: () => value !== state.language && invoke("set_language", { language: value }) }, label))),
      h("h3", null, T.about),
      h("section", null, line("Airtwine", T.license, h("span.faint", null, `${T.version} ${version}`))),
    ].filter(Boolean);
  });
}

// ---- Things that never change ----

/** A field that grows with the text, its button, and Enter to send. Returns what sizes it again. */
function composer(field, button, label, deliver) {
  const fit = () => {
    field.style.height = "";
    if (field.scrollHeight > 38) field.style.height = `${Math.min(field.scrollHeight, 140)}px`;
    button.disabled = field.disabled || !field.value.trim();
  };
  const send = async () => {
    const text = field.value;
    if (!text.trim()) return;
    field.value = "";
    fit();
    if (!(await deliver(text)) && !field.value) {
      field.value = text;
      fit();
    }
  };
  field.oninput = fit;
  field.onkeydown = (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      send();
    }
  };
  button.append(icon("arrow-up", 20));
  button.title = label;
  button.setAttribute("aria-label", label);
  button.onclick = send;
  button.disabled = true;
  return fit;
}
$("write").placeholder = T.write;
const fit = composer($("write"), $("send"), T.send, (text) => act("send_text", { id: current, text }));
composer($("shelf-write"), $("shelf-send"), T.shelfAdd, (text) => act("shelve_text", { text }));
$("shelf-write").placeholder = T.shelfWrite;
$("shelf-pick").append(icon("plus", 22));
$("shelf-pick").title = T.shelfPick;
$("shelf-pick").setAttribute("aria-label", T.shelfPick);
$("shelf-pick").onclick = () => act("shelve_picked");
const fitReply = composer($("reply"), $("post"), T.send, (text) => act("reply_notice", { id: alert, text }));
const fitSms = composer($("sms"), $("sms-send"), T.send, texts.send);
$("sms").placeholder = T.textsWrite;
$("pick").append(icon("plus", 22));
$("pick").title = T.fileTip;
$("pick").setAttribute("aria-label", T.fileTip);
$("pick").onclick = () => act("pick_files", { id: current });
$("empty").append(h("b", null, T.empty), h("p", null, T.emptyHint));
$("away").append(icon("wifi-slash", 18), T.away);
$("title").textContent = T.settings;

// Tauri moves the window only by what is marked. This adds everything between that, up to the edge.
document.addEventListener("mousedown", (event) => {
  const { target, button, clientY, detail } = event;
  if (button || clientY > 70 || target.closest("button, input, textarea, a")) return;
  if (target.matches("[data-tauri-drag-region]") || !(target.closest(".top, header, #rail") || target.contains(document.querySelector("main")) || target.matches("main, #list"))) return;
  event.preventDefault();
  invoke(detail === 2 ? "plugin:window|internal_toggle_maximize" : "plugin:window|start_dragging");
});

listen("drag", (event) => {
  const on = event.payload && (view === "shelf" || (view === "device" && device()));
  $("drop").hidden = !on;
  if (on) $("drop").firstElementChild.textContent = view === "shelf" ? T.shelfDrop : T.drop(device().name);
});
addEventListener("resize", () => state && controls());
addEventListener("contextmenu", (event) => event.target.closest("input,textarea,.words") || event.preventDefault());
listen("texts", (event) => texts[view === "texts" ? "refresh" : "missed"](event.payload));
listen("notices", (event) => onAlerts(event.payload));
start(render).then(async () => {
  onAlerts(await invoke("notices"));
  await loadBoard(() => render(state));
});
