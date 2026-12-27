// A page's press through the proxy, by the scripts that this door serves: they are
// fetched as a browser fetches them, laid out by the paths they import each other
// by, and press for real. Prints what the page says of the press, one line of JSON.
// Run by cut_by_the_proxy.rs: node cut_press.mjs <folder>, which has the press in
// press.mjs: its session is in no argument.
import { mkdir, writeFile } from "node:fs/promises";
import dns from "node:dns";
import path from "node:path";
import { pathToFileURL } from "node:url";

const folder = process.argv[2];
const what = await import(pathToFileURL(path.join(folder, "press.mjs")).href);
const { port, landing, files, press, origin, cookie, viewer, login } = what.default;
const real = globalThis.fetch;
// Each name is the proxy's on this machine.
dns.lookup = (_, options, back) => back(null, options.all ? [{ address: "127.0.0.1", family: 4 }] : "127.0.0.1", 4);
const base = (host) => "http://" + host + ":" + port;

// A script at the root asks for "../../../vendor/", which a browser reads from
// the root and a folder of three does here.
const at = (file) => path.join(folder, file.startsWith("/vendor/") ? file : path.join("a/b/c", file));
for (const file of files) {
  const got = await real(base(landing) + file);
  const text = await got.text();
  if (got.status !== 200 || !text) throw new Error(file + ": " + got.status);
  await mkdir(path.dirname(at(file)), { recursive: true });
  await writeFile(at(file), text);
}
await writeFile(path.join(folder, "package.json"), '{"type":"module"}');
// The chat's state is drawn from, which wants a browser. A press asks it for the
// header of its window alone.
await writeFile(at("/industry-chat.state.js"), "export const viewerHeaders = () => (" + JSON.stringify({ "X-Viewer": viewer }) + ");");
const load = (file) => import(pathToFileURL(at(file)).href);

// What the browser adds to a page's own request.
globalThis.fetch = (url, init = {}) => {
  const headers = { ...init.headers, origin, cookie };
  return real(base(new URL(origin).host) + url, { ...init, headers });
};

// What a page has of the person that it was drawn for, where a press looks for it.
globalThis.document = { querySelector: (what) => (what === "[data-login]" ? { dataset: { login } } : null) };

let done = false;
let said = "";
if (press.kind === "ticket") {
  const { call } = await load("/industry-ticket.wire.js");
  const { unsure, NO_ANSWER } = await load("/industry-ticket.model.js");
  // As industry-ticket.render.js says it.
  try {
    await call(press.path, press.body);
    done = true;
  } catch (e) {
    said = e.refused ? e.message : unsure(e.status ? e.message : NO_ANSWER);
  }
} else {
  const { post } = await load("/industry-chat.wire.js");
  const { ACTS, saidOf } = await load("/industry-chat-talk.model.js");
  const got = await post(press.factory, press.path, press.body ?? undefined);
  // What each part of the chat's page takes for its own yes.
  const yes = { say: got.answer.ok === true, move: got.answer.order, control: got.answer.holder };
  done = got.status === 200 && Boolean(yes[press.kind]);
  if (!done) said = saidOf(ACTS[press.kind], got);
}
console.log(JSON.stringify({ done, said }));
process.exit(0);
