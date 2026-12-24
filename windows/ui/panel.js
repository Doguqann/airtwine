import { act, face, fileIcon, fileStatus, gist, h, icon, iconButton, invoke, listen, music, start, status, time } from "./common.js";
import { T } from "./strings.js";

const top = h("div");
const card = h("div.music", { hidden: true });
const page = h("div.sheet");
const drop = h("div.drop", { hidden: true }, icon("file-arrow-up", 30), h("b", null, T.dropHere));
document.body.append(h("div.whole", null, top, card, page), drop);
const playing = music(card, () => measure());
let pinned = false;
let last;
let height = 0;
let current;
let alerts = [];

function onAlerts({ all }) {
  alerts = all;
  if (current) render(current);
}

function render(state) {
  current = state;
  const device = state.devices.find((d) => d.online) ?? state.devices[0];
  const news = alerts.filter((n) => n.device === device?.id && !n.gone).slice(0, 3);
  const items = state.items.filter((item) => item.device === device?.id).slice(news.length - 3).reverse();
  if (news.length > 2) items.length = 0;
  playing(device?.online ? device.id : null);
  const key = JSON.stringify([device, items, news, pinned]);
  if (key === last) return;
  last = key;
  const [above, below] = device ? view(device, items, news) : [nobody(), []];
  top.replaceChildren(...above);
  page.replaceChildren(...below.filter(Boolean));
  measure();
}

function measure() {
  const now = Math.ceil(document.querySelector(".whole").getBoundingClientRect().height);
  if (height && now !== height) invoke("ready", { height: now });
  height = now;
}

const openMain = () => invoke("open_main");
const nobody = () => [
  h("header", null, h("div.two.grow", null, h("b.name", null, "Airtwine"), h("span", null, T.offline))),
  h("button.button.accent.wide", { onclick: openMain }, icon("plus", 18), T.add),
];

function view(d, items, news) {
  const quick = (name, label, tip, on, onclick, disabled) =>
    h("button", { title: tip, "aria-pressed": String(on), onclick, disabled }, icon(on ? `${name}-fill` : name, 22), h("span", null, label));
  const id = d.id;
  return [[
    h("header", null,
      h("div.two.grow", null, h("b.name", null, d.name), h("span", null, status(d))),
      iconButton(pinned ? "push-pin-fill" : "push-pin", pinned ? T.unpin : T.pin, pin, { class: pinned ? "icon on" : "icon", "aria-pressed": String(pinned) }),
      iconButton("arrows-out-simple", T.open, openMain)),
    h("div.quick", null,
      quick("bell-ringing", d.ringing ? T.ringStop : T.ring, d.ringing ? T.ringStopTip : T.ringTip, d.ringing, () => act("ring", { id, on: !d.ringing }), !d.online),
      quick("clipboard-text", T.clipboard, T.clipboardTip, false, () => act("send_clipboard", { id })),
      quick("file-arrow-up", T.file, T.fileTip, false, () => act("pick_files", { id }))),
  ], [
    news.length > 0 && h("div.recent", null, news.map((n) =>
      h("button.row", { onclick: () => invoke("show_notice", { id: n.id }) }, face(n),
        h("span.two", null, h("b", null, n.title), h("span", null, gist(n))), h("time", null, time(n.time))))),
    items.length > 0 && h("div.recent", null, items.map((item) => {
      const open = () => act("open_item", { item: item.id, folder: false });
      const [name, title, sub] =
        item.kind === "file" ? [fileIcon(item.name), item.name, fileStatus(item, d.online)]
        : item.kind === "link" ? ["link-simple", new URL(item.url).hostname.replace(/^www\./, ""), item.url.replace(/^https?:\/\//, "")]
        : ["clipboard-text", item.text.trim().split("\n")[0], T.clipboard];
      return h("button.row", { onclick: item.kind === "text" ? () => act("copy_item", { item: item.id }) : open },
        h("span.tile", null, icon(name, 22)), h("span.two", null, h("b", null, title), h("span", null, sub)), h("time", null, time(item.time)));
    })),
  ]];
}

function pin() {
  pinned = !pinned;
  invoke("pin_panel", { on: pinned });
  render(current);
}

listen("drag", (event) => (drop.hidden = !event.payload || !current?.devices.length));

addEventListener("keydown", (event) => event.key === "Escape" && invoke("window_action", { action: "close" }));
addEventListener("contextmenu", (event) => event.preventDefault());
listen("notices", (event) => onAlerts(event.payload));
invoke("notices").then(onAlerts).then(() => start(render, () => height));
