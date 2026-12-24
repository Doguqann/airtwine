/** The box that this computer and the phones have in common. */
import { act, day, fileIcon, h, icon, iconButton, invoke, large, listen, size, time } from "./common.js";
import { T } from "./strings.js";

let all = [];
let route = null;
let head = () => {};
/** Item id to what is on the screen for it. */
const shown = new Map();

const box = () => document.getElementById("shelf");

/** `one` is a connected phone, if there is any. */
export function show(one, changed) {
  route = one?.route;
  head = changed;
}

export const key = () => all.length;

export const top = (drag) => h("div.two.grow", drag, h("b.name", drag, T.shelf), h("span", drag, T.shelfHint));

function take(rows) {
  all = rows;
  head();
  const nodes = all.map((item) => {
    const key = JSON.stringify(item);
    const old = shown.get(item.id);
    if (old?.key === key) return old.node;
    const node = card(item);
    shown.set(item.id, { key, node });
    return node;
  });
  for (const id of [...shown.keys()]) if (!all.some((item) => item.id === id)) shown.delete(id);
  if (!all.length) {
    nodes.push(h("div.nothing", null, h("span.tile.big", null, icon("tray", 32)), h("b", null, T.shelfNone), h("p", null, T.shelfNoneHint)));
  }
  const place = box().scrollTop;
  box().replaceChildren(...nodes);
  box().scrollTop = place;
}

function card(item) {
  const run = (command, args) => () => act(command, { item: item.id, ...args });
  const about = [`${day(item.time)} ${time(item.time)}`, item.from];
  const tools = [
    iconButton(item.pinned ? "push-pin-fill" : "push-pin", item.pinned ? T.clipUnpin : T.shelfPin, run("pin_shelved", { on: !item.pinned }), { class: item.pinned ? "icon on" : "icon" }),
    iconButton("trash", T.shelfRemove, () => remove(item)),
  ];
  if (item.kind === "note") {
    tools.unshift(iconButton("copy", T.copy, run("copy_shelved")));
    return h("article", null, h("div.two.grow", null, h("p.words", null, item.text), h("span", null, about.join(", "))), h("div.tools", null, tools));
  }
  let name = item.name;
  let picture = "link-simple";
  let what = T.openFile;
  let go = run("open_shelved");
  if (item.kind === "link") {
    const url = new URL(item.url);
    name = url.hostname.replace(/^www\./, "") + decodeURI(url.pathname + url.search).replace(/^\/$/, "");
    tools.unshift(iconButton("copy", T.copy, run("copy_shelved")));
  } else {
    picture = fileIcon(item.name);
    about.push(size(item.size));
    if (item.here) {
      tools.unshift(iconButton("download-simple", T.shelfSave, run("save_shelved")));
    } else {
      what = T.photosDownload;
      go = item.done == null ? () => large(route, item.size, run("open_shelved")) : null;
      about.splice(1, 2, item.done == null ? `${size(item.size)}, ${T.shelfAway}` : T.running(size(item.done), size(item.size)));
    }
  }
  const inside = [h("span.tile", null, icon(picture, 22)), h("span.two.grow", null, h("b", { title: item.url ?? item.name }, name), h("span", null, about.join(", ")))];
  return h("article", null, go ? h("button.open", { title: what, onclick: go }, inside) : h("div.open", null, inside), h("div.tools", null, tools),
    item.done != null && h("span.bar", null, h("i", { style: `width:${(100 * item.done) / Math.max(item.size, 1)}%` })));
}

/** Asks first, except for a note, which is quickly written again. */
function remove(item) {
  const go = () => act("remove_shelved", { item: item.id });
  if (item.kind !== "file" && !item.pinned) return go();
  const dialog = h("dialog", { onclose: () => dialog.remove(), onclick: (event) => event.target === dialog && dialog.close() }, h("div", null,
    h("h2", null, T.shelfRemoveTitle), h("p", null, T.shelfRemoveHint),
    h("div.buttons", null,
      h("button.button", { onclick: () => dialog.close() }, T.cancel),
      h("button.button.accent", { onclick: () => { dialog.close(); go(); } }, T.forgetYes))));
  document.body.append(dialog);
  dialog.showModal();
}

listen("shelf", (event) => take(event.payload));
export const again = () => invoke("shelf").then(take);
