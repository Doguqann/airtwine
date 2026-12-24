import { ICONS } from "./icons.js";
import { act, h, icon, iconButton, invoke, listen, notice } from "./common.js";
import { T } from "./strings.js";

/** Every phone knows these. */
const TILE_ICONS = `play-fill pause-fill skip-back-fill skip-forward-fill speaker-low speaker-high speaker-slash microphone microphone-slash
  music-notes film-strip record screencast camera image monitor-play presentation-chart desktop cards app-window squares-four globe
  folder file terminal-window code keyboard cursor-click lightning star house envelope calculator game-controller timer lightbulb
  scissors paint-brush copy clipboard-text magnifying-glass eye-slash moon sun lock-simple power`.split(/\s+/);
const COLORS = ["", "orange", "red", "yellow", "green", "blue", "purple"];
const KINDS = ["open", "keys", "command", "text", "microphone", "steps"];
const STEP_KINDS = ["open", "keys", "text", "wait", "command", "microphone"];
const MODIFIERS = [[0x11, "Ctrl"], [0x12, "Alt"], [0x10, "Shift"], [0x5b, "Win"]];
const SPECIAL = [0xb3, 0xb0, 0xb1, 0xaf, 0xae, 0xad, 0x2c];
const NAMES = { 0x08: "Backspace", 0x09: "Tab", 0x0d: "Enter", 0x1b: "Esc", 0x20: T.keySpace, 0x21: "Page Up", 0x22: "Page Down", 0x23: "End", 0x24: "Home", 0x25: "←", 0x26: "↑", 0x27: "→", 0x28: "↓", 0x2d: "Insert", 0x2e: "Delete", ...T.keyNames };

let pages = [];
let current = null;
let again = () => {};
const page = () => pages.find((p) => p.id === current) ?? pages[0];
const id = () => crypto.randomUUID();
const keyName = (code) => NAMES[code] ?? (code >= 0x70 && code <= 0x87 ? `F${code - 0x6f}` : /[0-9A-Z]/.test(String.fromCharCode(code)) ? String.fromCharCode(code) : `#${code}`);
const chord = (keys) => keys.map((code) => MODIFIERS.find(([m]) => m === code)?.[1] ?? keyName(code)).join(" + ");

export async function load(changed) {
  again = changed;
  pages = await invoke("board");
  again();
}

function save() {
  invoke("save_board", { pages });
  again();
}

export const key = () => [pages, current];

export function pageList(ask) {
  return [
    h("header", { "data-tauri-drag-region": true }, h("h1", { "data-tauri-drag-region": true }, T.buttons),
      iconButton("plus", T.pageAdd, () => {
        const fresh = { id: id(), name: T.pageNew, program: "", tiles: [] };
        pages.push(fresh);
        current = fresh.id;
        save();
        editPage(ask, fresh);
      }, { class: "icon filled" })),
    h("div.rows", null, pages.map((p) =>
      h("button.row", { "aria-current": p === page() && "true", onclick: () => { current = p.id; again(); } },
        h("span.two", null, h("b", null, p.name), h("span", null, p.program ? T.pageFor(p.program) : T.tileCount(p.tiles.length)))))),
  ];
}

export function pageHead(ask) {
  const p = page();
  const drag = { "data-tauri-drag-region": true };
  if (!p) return [h("div.grow", drag)];
  return [
    h("div.two.grow", drag, h("b.name", drag, p.name), h("span", drag, p.program ? T.pageFor(p.program) : T.pageAlways)),
    iconButton("pencil-simple", T.pageEdit, () => editPage(ask, p)),
  ];
}

export function grid(ask) {
  const p = page();
  if (!p) return [h("div.nothing", null, h("b", null, T.noPages), h("p", null, T.noPagesHint))];
  const tiles = p.tiles.map((tile) => {
    const node = h("button.key", { "data-id": tile.id, title: summary(tile.action) }, h(`span.${tile.color || "plain"}`, null, icon(ICONS[tile.icon] ? tile.icon : "lightning", 26)), h("b", null, tile.label));
    node.onclick = () => !node.moved && editTile(ask, p, tile);
    node.onpointerdown = (event) => event.button === 0 && carry(event, node, p);
    return node;
  });
  return [
    h("div.keys", null, tiles, h("button.key.new", { onclick: () => editTile(ask, p, null) }, h("span", null, icon("plus", 26)), h("b", null, T.tileAdd))),
    h("p.hint", null, T.gridHint),
  ];
}

/** Moves a button with the mouse to another place. */
function carry(start, node, p) {
  const box = node.parentElement;
  node.moved = false;
  const move = (event) => {
    if (!node.moved && Math.hypot(event.clientX - start.clientX, event.clientY - start.clientY) < 8) return;
    if (!node.moved) node.setPointerCapture(start.pointerId);
    node.moved = true;
    node.classList.add("moving");
    const over = document.elementsFromPoint(event.clientX, event.clientY).find((el) => el !== node && el.matches?.(".key:not(.new)"));
    if (!over) return;
    const all = [...box.children];
    box.insertBefore(node, all.indexOf(node) < all.indexOf(over) ? over.nextSibling : over);
  };
  const end = () => {
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
    node.classList.remove("moving");
    if (!node.moved) return;
    const order = [...box.children].map((child) => child.dataset.id);
    p.tiles.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    save();
  };
  addEventListener("pointermove", move);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
}

function summary(action) {
  switch (action.kind) {
    case "keys": return chord(action.keys);
    case "open": return action.what;
    case "command": return `${action.file} ${action.args}`.trim();
    default: return T.kinds[action.kind];
  }
}

// ---- The windows for changing them ----

const field = (label, control, hint) => h("label.field", null, h("b", null, label), control, hint && h("span.faint", null, hint));
const input = (value, onchange, props) => {
  const node = h("input", { value, spellcheck: "false", ...props });
  node.oninput = () => onchange(node.value);
  return node;
};
function pick(options, value, onpick, props) {
  const node = h("div.pick", { role: "group", ...props }, options.map(([key, label]) =>
    h("button", { "aria-pressed": String(key === value), onclick: (event) => {
      for (const button of node.children) button.setAttribute("aria-pressed", String(button === event.currentTarget));
      onpick(key);
    } }, label)));
  return node;
}

async function editPage(ask, p) {
  const programs = await invoke("open_programs").catch(() => []);
  const draft = { name: p.name, program: p.program };
  const name = input(p.name, (value) => (draft.name = value), { maxlength: 40 });
  const all = [...new Set([p.program, ...programs])].filter(Boolean);
  const select = h("select", null, h("option", { value: "" }, T.pageAlways), all.map((one) => h("option", { value: one, selected: one === p.program }, one)));
  select.onchange = () => (draft.program = select.value);
  const dialog = ask(h("h2", null, T.pageEdit), field(T.pageName, name), field(T.pageProgram, select, T.pageProgramHint),
    h("div.buttons", null,
      h("button.button.left", { onclick: () => {
        const twice = dialog.querySelector(".left");
        // Everything on it goes too, so one click is not enough.
        if (p.tiles.length && !twice.sure) return (twice.sure = true), (twice.textContent = T.sure);
        pages = pages.filter((one) => one !== p);
        dialog.close();
        save();
      } }, T.forgetYes),
      h("button.button", { onclick: () => dialog.close() }, T.cancel),
      h("button.button.accent", { onclick: () => {
        p.name = draft.name.trim() || p.name;
        p.program = draft.program;
        dialog.close();
        save();
      } }, T.save)));
  name.select();
}

function editTile(ask, p, old) {
  const tile = structuredClone(old ?? { id: id(), label: "", icon: "lightning", color: "", confirm: false, action: blank("open") });
  const look = h("div.look");
  const paint = () => {
    for (const button of icons.children) button.setAttribute("aria-pressed", String(button.ariaLabel === tile.icon));
    look.replaceChildren(h("div.key", null, h(`span.${tile.color || "plain"}`, null, icon(tile.icon, 26)), h("b", null, tile.label || T.tileName)));
  };
  const name = input(tile.label, (value) => { tile.label = value; paint(); }, { maxlength: 30, placeholder: T.tileNameHint });
  const icons = h("div.icons", { role: "group", "aria-label": T.tileIcon }, TILE_ICONS.map((one) =>
    h("button", { "aria-label": one, onclick: () => { tile.icon = one; paint(); } }, icon(one, 18))));
  paint();
  const colors = h("div.colors", { role: "group", "aria-label": T.tileColor }, COLORS.map((one) =>
    h(`button.${one || "plain"}`, { "aria-pressed": String(one === tile.color), title: T.colors[one || "plain"], "aria-label": T.colors[one || "plain"], onclick: (event) => {
      tile.color = one;
      for (const button of colors.children) button.setAttribute("aria-pressed", String(button === event.currentTarget));
      paint();
    } })));
  const inside = h("div.action");
  const show = () => inside.replaceChildren(...actionFields(tile.action));
  show();
  const kinds = pick(KINDS.map((kind) => [kind, T.kinds[kind]]), tile.action.kind, (kind) => {
    tile.action = blank(kind);
    if (!old && tile.icon === "lightning") tile.icon = { open: "app-window", keys: "keyboard", command: "terminal-window", text: "clipboard-text", microphone: "microphone-slash" }[kind] ?? "lightning";
    paint();
    show();
  }, { class: "pick wrap" });
  const confirm = h("button.switch", { role: "switch", "aria-checked": String(tile.confirm), "aria-label": T.tileConfirm, onclick: () => {
    tile.confirm = !tile.confirm;
    confirm.setAttribute("aria-checked", String(tile.confirm));
  } });
  const output = h("pre.words", { hidden: true });
  const keep = () => {
    const missing = lacks(tile.action);
    if (missing) return notice(missing), false;
    tile.label = tile.label.trim() || T.kinds[tile.action.kind];
    const at = p.tiles.findIndex((one) => one.id === tile.id);
    if (at < 0) p.tiles.push(structuredClone(tile));
    else p.tiles[at] = structuredClone(tile);
    save();
    return true;
  };
  const dialog = ask(
    h("div.sheet", null,
      h("div.side-look", null, look, colors, icons),
      h("div.grow", null, field(T.tileName, name), h("div.field", null, h("b", null, T.tileDoes), kinds, inside),
        h("div.line", null, h("div.two.grow", null, h("b", null, T.tileConfirm), h("span", null, T.tileConfirmHint)), confirm), output)),
    h("div.buttons", null,
      old && h("button.button.left", { onclick: () => { p.tiles = p.tiles.filter((one) => one.id !== tile.id); dialog.close(); save(); } }, T.forgetYes),
      h("button.button", { onclick: () => dialog.close() }, T.cancel),
      h("button.button", { onclick: async () => {
        if (!keep()) return;
        old = tile;
        output.hidden = false;
        output.textContent = "";
        testing = { output, run: await invoke("try_tile", { tile: tile.id, values: [] }) };
        early.splice(0).forEach(hear);
      } }, T.tryIt),
      h("button.button.accent", { onclick: () => keep() && dialog.close() }, T.save)));
  dialog.classList.add("big");
  dialog.addEventListener("close", () => {
    if (testing?.output === output) invoke("stop_test", { run: testing.run });
  });
  if (!old) name.focus();
}

/** Words can come before the number of the run does. */
const early = [];
let testing = null;
function hear([run, text, ending]) {
  if (!testing) return early.push([run, text, ending]);
  if (run > testing.run) return early.push([run, text, ending]);
  if (run < testing.run) return;
  testing.output.append(text);
  if (ending) testing.output.append(h("b", null, T.endings[ending]));
  testing.output.scrollTop = testing.output.scrollHeight;
}
listen("output", (event) => hear(event.payload));

function blank(kind) {
  switch (kind) {
    case "keys": return { kind, keys: [] };
    case "open": return { kind, what: "" };
    case "text": return { kind, text: "" };
    case "command": return { kind, file: "", args: "", limit: 60 };
    case "wait": return { kind, time: 500 };
    case "steps": return { kind, steps: [blank("open")] };
    default: return { kind };
  }
}

function lacks(action) {
  switch (action.kind) {
    case "keys": return !action.keys.length && "no-keys";
    case "open": return !action.what.trim() && "no-target";
    case "command": return !action.file.trim() && "no-target";
    case "steps": return action.steps.map(lacks).find(Boolean);
    default: return false;
  }
}

function actionFields(action) {
  const browse = (put) => iconButton("folder-open", T.browse, async () => {
    const file = await invoke("pick_program");
    if (file) put(file);
  }, { class: "icon filled" });
  const withBrowse = (field, hint) => {
    const box = input(action[field], (value) => (action[field] = value), { placeholder: hint });
    return h("div.with", null, box, browse((file) => (box.value = action[field] = file)));
  };
  switch (action.kind) {
    case "keys": return [keyFields(action)];
    case "open": return [withBrowse("what", T.openHint)];
    case "text": {
      const box = h("textarea", { rows: 3, placeholder: T.textHint, maxlength: 4000 });
      box.value = action.text;
      box.oninput = () => (action.text = box.value);
      return [box];
    }
    case "command": {
      const limit = input(action.limit, (value) => (action.limit = Math.max(0, Math.min(86400, Math.floor(Number(value)) || 0))), { type: "number", min: 0, max: 86400, class: "short", "aria-label": T.limit });
      return [
        withBrowse("file", T.fileHint),
        input(action.args, (value) => (action.args = value), { placeholder: T.argsHint, "aria-label": T.args }),
        h("span.faint", null, T.fieldsHint),
        h("div.with", null, limit, h("span", null, T.limit)),
      ];
    }
    case "wait": {
      const seconds = input(action.time / 1000, (value) => (action.time = Math.round(Math.max(0, Math.min(60, Number(value) || 0)) * 1000)), { type: "number", min: 0, max: 60, step: 0.1, class: "short", "aria-label": T.seconds });
      return [h("div.with", null, seconds, h("span", null, T.seconds))];
    }
    case "steps": return [stepFields(action)];
    default: return [h("span.faint", null, T.microphoneHint)];
  }
}

function keyFields(action) {
  const known = MODIFIERS.map(([code]) => code);
  const main = () => action.keys.find((code) => !known.includes(code));
  const set = (modifiers, code) => (action.keys = [...known.filter((one) => modifiers.has(one)), ...(code ? [code] : [])]);
  const held = () => new Set(action.keys.filter((code) => known.includes(code)));
  const catcher = h("button.button.catch");
  const special = h("select", { "aria-label": T.keySpecial }, h("option", { value: "" }, T.keySpecial), SPECIAL.map((code) => h("option", { value: code }, keyName(code))));
  const show = () => {
    catcher.textContent = main() ? keyName(main()) : T.keyPress;
    special.value = SPECIAL.includes(main()) ? main() : "";
    [...mods.children].forEach((button, at) => button.setAttribute("aria-pressed", String(held().has(known[at]))));
  };
  const mods = h("div.pick", { role: "group" }, MODIFIERS.map(([code, label]) => h("button", { onclick: () => {
    const now = held();
    if (!now.delete(code)) now.add(code);
    set(now, main());
    show();
  } }, label)));
  // The numbers that the page gets are those of Windows.
  catcher.onkeydown = (event) => {
    if (event.keyCode === 9 && !event.ctrlKey) return;
    event.preventDefault();
    event.stopPropagation();
    const now = held();
    if (event.ctrlKey) now.add(0x11);
    if (event.altKey) now.add(0x12);
    if (event.shiftKey) now.add(0x10);
    if ([0x10, 0x11, 0x12, 0x5b, 0x5c].includes(event.keyCode)) return;
    set(now, event.keyCode);
    show();
  };
  special.onchange = () => { set(held(), Number(special.value)); show(); };
  show();
  return h("div.with", null, mods, catcher, special);
}

function stepFields(action) {
  const box = h("div.steps");
  const show = () => box.replaceChildren(...action.steps.map((step, at) => {
    const kind = h("select", { "aria-label": T.tileDoes }, STEP_KINDS.map((one) => h("option", { value: one, selected: one === step.kind }, T.kinds[one])));
    kind.onchange = () => { action.steps[at] = blank(kind.value); show(); };
    return h("div.step", null, h("div.with", null, h("b", null, String(at + 1)), kind, h("span.grow"),
      at > 0 && iconButton("arrow-up", T.moveUp, () => { [action.steps[at - 1], action.steps[at]] = [step, action.steps[at - 1]]; show(); }),
      action.steps.length > 1 && iconButton("trash", T.forgetYes, () => { action.steps.splice(at, 1); show(); })), actionFields(step));
  }), h("button.button", { onclick: () => { action.steps.push(blank("open")); show(); } }, icon("plus", 18), T.stepAdd));
  show();
  return box;
}
