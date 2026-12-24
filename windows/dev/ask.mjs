// Runs JavaScript inside the running program: node ask.mjs PAGE "expression" [picture.png]
// The program must be started with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333
import { writeFileSync } from "node:fs";
const [page, expression, picture] = process.argv.slice(2);
const pages = await (await fetch("http://127.0.0.1:9333/json")).json();
const target = pages.find((p) => (page === "main" ? !/panel|clips/.test(p.url) : p.url.includes(page)));
if (!target) throw new Error(`no ${page}: ${pages.map((p) => p.url)}`);
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok) => (socket.onopen = ok));
let id = 0;
const call = (method, params) => new Promise((ok) => {
  const mine = ++id;
  socket.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id === mine) ok(m.result ?? m.error); });
  socket.send(JSON.stringify({ id: mine, method, params }));
});
const got = await call("Runtime.evaluate", { expression, awaitPromise: true, replMode: true, returnByValue: true });
console.log(got.exceptionDetails ? got.exceptionDetails.exception.description : JSON.stringify(got.result.value));
if (picture) writeFileSync(picture, Buffer.from((await call("Page.captureScreenshot", {})).data, "base64"));
socket.close();
