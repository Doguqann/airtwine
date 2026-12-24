import { act, day, h, icon, iconButton, invoke, listen, start, time } from "./common.js";
import { T } from "./strings.js";

const field = h("input", { placeholder: T.search, spellcheck: "false", "aria-label": T.search, autofocus: true });
const rows = h("div.rows", { role: "listbox", "aria-label": T.history });
const nothing = h("div.nothing", { hidden: true });
document.body.append(h("header", null, h("label.search", null, icon("magnifying-glass", 18), field)), rows, nothing);

let all = [];
let at = 0;
/** Pictures that were read already. */
const pictures = new Map();
const observer = new IntersectionObserver((entries) => {
  for (const { isIntersecting, target } of entries) {
    if (!isIntersecting) continue;
    observer.unobserve(target);
    const id = target.dataset.id;
    invoke("clip_picture", { id }).then((data) => {
      if (!data) return;
      pictures.set(id, data);
      target.src = data;
    });
  }
});

async function load() {
  const query = field.value;
  const found = await invoke("clips", { query });
  if (query !== field.value) return;
  all = found;
  at = Math.min(at, Math.max(all.length - 1, 0));
  observer.disconnect();
  rows.replaceChildren(...all.map(row));
  rows.hidden = !all.length;
  nothing.hidden = all.length > 0;
  nothing.replaceChildren(...(query ? [h("b", null, T.notFound)] : [h("b", null, T.noClips), h("p", null, T.noClipsHint)]));
  mark();
}

function row(clip, index) {
  const use = (paste) => act("use_clip", { id: clip.id, paste });
  let body;
  if (clip.kind === "text") body = h("p", null, clip.text);
  else {
    const scale = Math.min(352 / clip.width, 130 / clip.height, 1);
    body = h("img", { alt: T.picture(clip.width, clip.height), "data-id": clip.id, width: Math.round(clip.width * scale), height: Math.round(clip.height * scale), src: pictures.get(clip.id) });
    if (!body.src) observer.observe(body);
  }
  const when = [day(clip.time) === T.today ? time(clip.time) : day(clip.time), clip.kind === "picture" && T.picture(clip.width, clip.height), clip.from].filter(Boolean).join(", ");
  const stop = (work) => (event) => {
    event.stopPropagation();
    work();
  };
  return h("div.clip", { role: "option", onclick: () => use(true), onmousemove: () => index !== at && ((at = index), mark(true)) },
    body,
    h("div.foot", null, clip.pinned && icon("push-pin-fill", 14), h("span", null, when)),
    h("div.tools", null,
      iconButton("copy", T.clipCopy, stop(() => use(false)), { tabindex: -1 }),
      iconButton(clip.pinned ? "push-pin-fill" : "push-pin", clip.pinned ? T.clipUnpin : T.clipPin, stop(() => invoke("pin_clip", { id: clip.id, on: !clip.pinned })), { tabindex: -1 }),
      iconButton("trash", T.clipRemove, stop(() => invoke("remove_clip", { id: clip.id })), { tabindex: -1 })));
}

function mark(still) {
  [...rows.children].forEach((node, index) => node.setAttribute("aria-selected", String(index === at)));
  if (!still) rows.children[at]?.scrollIntoView({ block: "nearest" });
}

field.oninput = () => {
  at = 0;
  load();
};
addEventListener("keydown", (event) => {
  const clip = all[at];
  const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 6, PageUp: -6 }[event.key];
  if (event.key === "Escape") invoke("window_action", { action: "close" });
  else if (step) at = Math.min(Math.max(at + step, 0), all.length - 1);
  else if (event.key === "Enter" && clip) act("use_clip", { id: clip.id, paste: !event.ctrlKey });
  else if (event.key === "Delete" && clip && !field.value) invoke("remove_clip", { id: clip.id });
  else if (event.key === "p" && event.ctrlKey && clip) invoke("pin_clip", { id: clip.id, on: !clip.pinned });
  else return document.activeElement !== field && field.focus();
  event.preventDefault();
  mark();
});
addEventListener("contextmenu", (event) => event.preventDefault());
listen("clips", load);
load().then(() => start(() => {})).then(() => field.focus());
