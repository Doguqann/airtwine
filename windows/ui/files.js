/** The files on the phone. */
import { act, day, fileIcon, h, icon, iconButton, invoke, large, listen, notice, size } from "./common.js";
import { T } from "./strings.js";

let phone = null;
let online = false;
let route = null;
/** Names of folders, one inside the other. */
let path = [];
let folder = null;
let problem = null;
/** Grows with every question, so that late answers are thrown away. */
let round = 0;
let head = () => {};
/** Where the person was in the folders above. */
const places = new Map();

const box = () => document.getElementById("files");
const address = (at = path) => at.join("/");

export function show(device, changed) {
  head = changed;
  const back = device?.online && !online;
  online = Boolean(device?.online);
  route = device?.route;
  if (device?.id !== phone) {
    phone = device?.id ?? null;
    places.clear();
    enter([]);
  } else if (back && !folder) look();
}

/** The person comes back to this page, and the files may be different ones by now. */
export const again = () => online && phone && look();

export const key = () => [phone, online, path, folder?.trash];

/** Whether dropped files go into this folder. */
export const takes = () => Boolean(folder?.open && online);
export const here = () => path.at(-1);

const tell = () => invoke("look_at_folder", { phone: phone ?? "", path: takes() ? address() : null });

export const leave = () => invoke("look_at_folder", { phone: "", path: null });

function enter(next) {
  places.set(address(), box().scrollTop);
  path = next;
  folder = null;
  tell();
  box().replaceChildren();
  head();
  look();
}

export const up = () => path.length && enter(path.slice(0, -1));

async function look() {
  const mine = ++round;
  if (!phone || !online) return empty("offline");
  try {
    const answer = await invoke("phone_folder", { phone, path: address() });
    if (mine !== round) return;
    problem = null;
    folder = answer;
    tell();
    head();
    draw();
  } catch (word) {
    if (mine !== round) return;
    // The folder was deleted, or the switch on the phone is off by now.
    if (word === "phone-file-gone" && path.length) return enter([]);
    folder = null;
    tell();
    empty(word);
  }
}

function empty(word) {
  problem = word;
  const [title, hint] = T.filesNone[word] ?? T.filesNone.failed;
  box().replaceChildren(h("div.nothing", null, h("span.tile.big", null, icon("folder", 32)), h("b", null, title), hint && h("p", null, hint)));
}

function draw() {
  if (!folder.entries.length) return empty("empty");
  // The same folder once more stays where it was.
  const place = box().querySelector(".row") ? box().scrollTop : (places.get(address()) ?? 0);
  box().replaceChildren(...folder.entries.map(row), ...(folder.more ? [h("p.hint", null, T.filesMore)] : []));
  box().scrollTop = place;
}

function row(one) {
  const about = [!one.folder && size(one.size), one.time > 0 && day(one.time)].filter(Boolean).join(", ");
  const target = [...path, one.name];
  const fetch = () => act("fetch_file", { phone, path: address(target) });
  const open = h("button.open", { title: one.name, onclick: () => (one.folder ? enter(target) : large(route, one.size, fetch)) },
    h("span.tile", null, icon(one.folder ? "folder" : fileIcon(one.name), 22)),
    h("span.two", null, h("b", null, one.name), about && h("span", null, about)),
    icon(one.folder ? "caret-right" : "download-simple", 18));
  // The phone itself and its memory card stay what they are.
  if (!path.length) return h("div.row", null, open);
  open.onkeydown = (event) => {
    if (event.key === "F2") rename(one, target);
    else if (event.key === "Delete") remove(one, target);
  };
  return h("div.row", null, open, h("div.tools", null,
    iconButton("pencil-simple", T.filesRename, () => rename(one, target)), iconButton("trash", T.filesDelete, () => remove(one, target))));
}

/** `go` says whether the question is answered. */
function question(title, inside, yes, go) {
  const button = h("button.button.accent", { onclick: () => go() && dialog.close() }, yes);
  const dialog = h("dialog", { onclose: () => dialog.remove(), onclick: (event) => event.target === dialog && dialog.close() }, h("div", null,
    h("h2", null, title), inside, h("div.buttons", null, h("button.button", { onclick: () => dialog.close() }, T.cancel), button)));
  document.body.append(dialog);
  dialog.showModal();
  return button;
}

async function change(command, args) {
  await act(command, { phone, ...args });
  look();
}

function remove(one, target) {
  question(T.filesDeleteTitle(one.name), h("p", null, folder.trash ? T.filesGoneHint : T.filesDeleteHint), T.filesDelete, () => {
    change("delete_file", { path: address(target) });
    return true;
  });
}

const isGoodName = (name) => name && !name.startsWith(".") && !name.endsWith(".") && !/[\\/:*?"<>|\p{Cc}]/u.test(name);

function rename(one, target) {
  const input = h("input", { value: one.name, "aria-label": T.filesRename, spellcheck: "false", maxlength: 200 });
  const wrong = h("p.wrong", { role: "alert" });
  const button = question(T.filesRename, h("div", null, input, wrong), T.save, () => {
    const name = input.value.trim();
    if (name === one.name) return true;
    if (!isGoodName(name)) return void (wrong.textContent = T.filesBadName);
    change("rename_file", { path: address(target), name });
    return true;
  });
  input.onkeydown = (event) => event.key === "Enter" && button.click();
  input.focus();
  // The end says what kind of file it is, and rarely changes.
  const end = one.folder ? -1 : one.name.lastIndexOf(".");
  input.setSelectionRange(0, end > 0 ? end : one.name.length);
}

const put = () => (takes() ? act("put_files", { phone, path: address() }) : notice("changes-off"));

listen("sent", () => document.body.dataset.view === "files" && takes() && look());

addEventListener("keydown", (event) => {
  if (document.body.dataset.view === "files" && event.key === "Backspace" && !event.target.matches("input,textarea")) up();
});

export const top = (name, drag) => [
  path.length > 0 && iconButton("caret-left", T.filesUp, up),
  h("div.two.grow", drag, h("b.name", drag, path.at(-1) ?? T.files), h("span", drag, path.length > 1 ? path.slice(0, -1).join(" / ") : name)),
  path.length > 0 && folder && !folder.trash && iconButton("plus", T.filesPut, put),
].filter(Boolean);
