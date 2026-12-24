/** The text messages of the phone. They stay there, this only shows them. */
import { day, h, icon, iconButton, invoke, notice, time } from "./common.js";
import { T } from "./strings.js";

const $ = (id) => document.getElementById(id);

let phone = null;
let online = false;
let query = "";
let threads = [];
let people = [];
let moreThreads = false;
let problem = null;
/** What is open: { id, name, number }. The id is "0" for somebody new. */
let open = null;
let texts = [];
let moreTexts = false;
/** Grows with every question, so that late answers are thrown away. */
let round = 0;
let talk = 0;
let head = () => {};
/** The phone lets only its own app mark something as read, so this remembers what was seen here. */
const seen = new Map();

const who = (one) => one.name || one.number || T.unknown;
export const key = () => [phone, online, open?.id, open?.number, open && who(open)];
export const canWrite = () => Boolean(online && open && /^[+*#\d][\d\s()#*-]{2,}$/.test(open.number));

const field = h("input", { placeholder: T.textsSearch, spellcheck: "false", "aria-label": T.textsSearch });
const rows = h("div.rows");
let typing;
field.oninput = () => {
  clearTimeout(typing);
  typing = setTimeout(() => {
    query = field.value.trim();
    look(true);
  }, 250);
};
rows.onscroll = () => rows.scrollTop + rows.clientHeight > rows.scrollHeight - 300 && moreThreads && look(false);

/** The left side. */
export const aside = (drag) => [
  h("header", drag, h("h1", drag, T.texts), iconButton("note-pencil", T.textsNew, fresh, { class: "icon filled" })),
  h("label.search", null, icon("magnifying-glass", 18), field), rows,
];

export function show(device, changed) {
  head = changed;
  const back = device?.online && !online;
  online = Boolean(device?.online);
  if (device?.id !== phone) {
    phone = device?.id ?? null;
    query = field.value = "";
    threads = [];
    people = [];
    enter(null);
    look(true);
  } else if (back) refresh();
  else if (!online && !threads.length) empty("offline");
}

/** The person comes back to this page and may have changed something on the phone. */
export function again() {
  if (online && stale) refresh();
  else if (online && problem) look(true);
}

/** Something changed while another page was open. */
let stale = false;
export const missed = (id) => (stale ||= id === phone);

/** Something on the phone changed. */
export function refresh(id = phone) {
  if (id !== phone) return;
  stale = false;
  if (!query) look(true);
  if (open) load(true);
}

function empty(word) {
  problem = word;
  draw();
  rest();
}

let looking = false;
async function look(anew) {
  if (!phone) return empty("offline");
  if (!online) return threads.length || empty("offline");
  if (looking && !anew) return;
  looking = true;
  const mine = ++round;
  try {
    const answer = await invoke("threads", { phone, skip: anew ? 0 : threads.length, query });
    if (mine !== round) return;
    problem = null;
    threads = anew ? answer.some : threads.concat(answer.some);
    moreThreads = answer.more;
    people = answer.people;
    draw();
    rest();
  } catch (word) {
    if (mine !== round) return;
    if (threads.length && !anew) notice(word);
    else {
      threads = [];
      empty(word);
    }
  } finally {
    if (mine === round) looking = false;
  }
}

const stamp = (ms) => (day(ms) === T.today ? time(ms) : day(ms));

function draw() {
  const top = rows.scrollTop;
  rows.replaceChildren(
    ...people.map((one) => row(one, one.number, () => enter({ id: "0", ...one }))),
    ...threads.map((one) => {
      const unread = !query && one.unread && !(seen.get(one.id) >= one.time) ? one.unread : 0;
      return row(one, one.mine ? `${T.you}: ${one.text}` : one.text, () => enter(one), one.time, unread);
    }));
  if (!rows.children.length && !problem && online) rows.append(h("p.hint", null, query ? T.textsNotFound : T.textsNone.none[0]));
  rows.scrollTop = top;
}

function row(one, below, onclick, at, unread) {
  const on = open && (one.id ? open.id === one.id : open.number === one.number);
  return h("button.row", { "aria-current": on && "true", onclick },
    h("span.tile", null, icon("user", 22)),
    h("span.two", null, h("b", null, who(one)), h("span", null, below)),
    at && h("span.side", null, h("time", null, stamp(at)), unread > 0 && h("span.count", null, unread > 99 ? "99+" : String(unread))));
}

function enter(one) {
  open = one;
  texts = [];
  moreTexts = false;
  talk++;
  $("texts").replaceChildren();
  $("sms").value = "";
  if (one) {
    if (one.time) seen.set(one.id, one.time);
    load(true);
  }
  draw();
  rest();
  head();
  if (one && canWrite()) $("sms").focus();
}

/** The field for a number that is in no list. */
function fresh() {
  field.value = "";
  field.placeholder = T.textsWho;
  field.focus();
  field.onblur = () => (field.placeholder = T.textsSearch);
}

field.onkeydown = (event) => {
  const number = field.value.trim();
  if (event.key === "Enter" && /^[+\d][\d\s()-]{2,}$/.test(number)) enter({ id: "0", name: "", number });
};

/** What stands on the right while nothing is open. */
function rest() {
  const [title, hint] = open ? [] : problem ? (T.textsNone[problem] ?? T.textsNone.failed) : threads.length ? [T.textsPick] : T.textsNone.none;
  $("texts-none").hidden = Boolean(open);
  $("texts-none").replaceChildren(...[title && h("b", null, title), hint && h("p", null, hint)].filter(Boolean));
}

let loading = false;
async function load(anew) {
  if (loading && !anew) return;
  loading = true;
  const mine = ++talk;
  const { id, number } = open;
  try {
    const answer = await invoke("texts", { phone, thread: id, number, skip: anew ? 0 : texts.length });
    if (mine !== talk) return;
    const end = answer.some.at(-1)?.time;
    // Somebody may be reading old ones while a new one comes in.
    const older = anew && answer.more ? texts.filter((one) => one.time < end) : [];
    texts = anew ? answer.some.concat(older) : texts.concat(answer.some);
    if (!older.length) moreTexts = answer.more;
    if (texts.length) seen.set(id, Math.max(seen.get(id) ?? 0, texts[0].time));
    pour(anew);
  } catch (word) {
    if (mine === talk) notice(word);
  } finally {
    if (mine === talk) loading = false;
  }
}

function pour(anew) {
  const box = $("texts");
  const below = box.scrollHeight - box.scrollTop;
  const wasLow = below - box.clientHeight < 80;
  const nodes = [];
  let last;
  for (const one of texts.toReversed()) {
    const today = day(one.time);
    if (today !== last) nodes.push(h("div.day", null, today));
    last = today;
    const state = one.failed ? T.textFailed : one.waiting ? T.textWaiting : time(one.time);
    nodes.push(h(`div.item${one.mine ? ".own" : ""}`, null, h("div.bubble.words", null, one.text, h("time", null, state))));
  }
  box.replaceChildren(...nodes);
  box.scrollTop = anew && (wasLow || !box.dataset.of || box.dataset.of !== open.id) ? box.scrollHeight : box.scrollHeight - below;
  box.dataset.of = open.id;
}

$("texts").onscroll = () => open && moreTexts && $("texts").scrollTop < 200 && load(false);

export async function send(text) {
  try {
    await invoke("write_text", { phone, thread: open.id, number: open.number, text });
    // The phone tells when it is there. In case it does not, this looks once more.
    setTimeout(refresh, 1500);
    return true;
  } catch (word) {
    notice(word);
    return false;
  }
}

export const top = (drag) => open ? [h("span.tile", null, icon("user", 22)), h("div.two.grow", drag, h("b.name", drag, who(open)), h("span", drag, open.name ? open.number : T.textMessage))] : [h("div.grow", drag)];
