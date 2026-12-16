// The shell's relay of a framed annex view, checked in Node with no
// document: a stand-in fetch for the landing site's relay route, a
// stand-in element for <tehas-plugin-view>, and the relay contract of the
// factory's host/docs/frontend.md ("The annex relay"). Run by
// tests/it/islands.rs, or with:
// node --test crates/workshop/tests/shell_relay.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { RELOAD_EVENT, checkedPath, endOf, install, relayOf, sseReader } from "../assets/shell-relay.wire.js";

// A stand-in for the landing site: each call is kept, and `answer` gives
// the Response for it.
function fakeFetch(answer) {
  const calls = [];
  const fetch = async (url, opts = {}) => {
    const call = { url, method: opts.method, headers: { ...(opts.headers || {}) }, body: opts.body, credentials: opts.credentials, signal: opts.signal, redirect: opts.redirect };
    calls.push(call);
    return answer(call);
  };
  return { fetch, calls };
}

const json = (status, body, headers = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
const said = (status, why) =>
  new Response(JSON.stringify({ title: why, status }), { status, headers: { "content-type": "application/problem+json", "x-industry-relay": why } });

// A stream answer whose body the test writes, chunk by chunk.
function streamed(status = 200, headers = { "content-type": "text/event-stream" }) {
  let ctl;
  const body = new ReadableStream({ start: (c) => (ctl = c) });
  const enc = new TextEncoder();
  return {
    response: new Response(body, { status, headers }),
    send: (text) => ctl.enqueue(enc.encode(text)),
    close: () => ctl.close(),
    fail: () => ctl.error(new Error("cut")),
  };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

function sink() {
  const events = [];
  const ends = [];
  return { events, ends, event: (name, data) => events.push([name, data]), end: (why) => ends.push(why) };
}

test("a request goes to the annex's relay route with no credential of its own, and its answer is the status and body", async () => {
  const f = fakeFetch(() => json(200, { board: [1, 2] }));
  const relay = relayOf("obeya", f.fetch);
  const reply = await relay.request({ method: "GET", path: "f/acme-web/board?since=3", framed: "2.0.0" });
  assert.deepEqual(reply, { status: 200, body: { board: [1, 2] } });
  assert.equal(f.calls.length, 1);
  const c = f.calls[0];
  assert.equal(c.url, "/relay/obeya/f/acme-web/board?since=3");
  assert.equal(c.method, "GET");
  assert.equal(c.credentials, "same-origin");
  assert.equal(c.redirect, "error");
  // The relay's own header goes on every call: a page of another site
  // cannot send it without a preflight, and a plain http browser sends no
  // Sec-Fetch-Site or Origin on a read.
  assert.deepEqual(c.headers, { accept: "application/json", "x-industry-relay": "call", "x-industry-framed": "2.0.0" });
  assert.equal(c.body, undefined);
});

test("a write goes as a POST that names its method, with its body as JSON", async () => {
  const f = fakeFetch(() => json(201, { id: 7 }));
  const relay = relayOf("obeya", f.fetch);
  for (const method of ["POST", "PUT", "PATCH", "DELETE"]) {
    const reply = await relay.request({ method, path: "f/1/drafts", body: { title: "A" }, framed: null });
    assert.deepEqual(reply, { status: 201, body: { id: 7 } });
  }
  assert.deepEqual(
    f.calls.map((c) => [c.method, c.headers["x-industry-method"], c.headers["content-type"], c.body]),
    [
      ["POST", "POST", "application/json", '{"title":"A"}'],
      ["POST", "PUT", "application/json", '{"title":"A"}'],
      ["POST", "PATCH", "application/json", '{"title":"A"}'],
      ["POST", "DELETE", "application/json", '{"title":"A"}'],
    ],
  );
  // A null framed version sends no header for it.
  assert.ok(f.calls.every((c) => !("x-industry-framed" in c.headers)));
  // A write with no body sends none.
  await relay.request({ method: "DELETE", path: "f/1/drafts/2", framed: null });
  const last = f.calls.at(-1);
  assert.equal(last.body, undefined);
  assert.equal(last.headers["content-type"], undefined);
});

test("the annex's own refusal is a response; an answer that is not JSON is its text, and an empty one null", async () => {
  let next = () => json(403, { title: "Not yours." });
  const relay = relayOf("obeya", fakeFetch((c) => next(c)).fetch);
  assert.deepEqual(await relay.request({ method: "GET", path: "x", framed: null }), { status: 403, body: { title: "Not yours." } });
  next = () => new Response("plain words", { status: 200, headers: { "content-type": "text/plain" } });
  assert.deepEqual(await relay.request({ method: "GET", path: "x", framed: null }), { status: 200, body: "plain words" });
  next = () => new Response(null, { status: 204 });
  assert.deepEqual(await relay.request({ method: "GET", path: "x", framed: null }), { status: 204, body: null });
});

test("the relay's own outcomes end the call by their word: refused, down, reload, failed", async () => {
  for (const why of ["refused", "down", "reload", "failed"]) {
    const relay = relayOf("obeya", fakeFetch(() => said(why === "reload" ? 409 : 502, why)).fetch);
    assert.deepEqual(await relay.request({ method: "GET", path: "f/1/board", framed: "2.0.0" }), { why });
  }
  // A word outside the end's grammar is failed, never passed on.
  const odd = relayOf("obeya", fakeFetch(() => said(502, "Not A Word")).fetch);
  assert.deepEqual(await odd.request({ method: "GET", path: "x", framed: null }), { why: "failed" });
  // A fetch that throws is the annex not reachable.
  const thrown = relayOf("obeya", async () => {
    throw new TypeError("network");
  });
  assert.deepEqual(await thrown.request({ method: "GET", path: "x", framed: null }), { why: "down" });
});

test("a path the relay must refuse after one decode never reaches the network", async () => {
  const f = fakeFetch(() => json(200, {}));
  const relay = relayOf("obeya", f.fetch);
  for (const path of [
    "",
    "/f/1",
    "//other.example/x",
    "../x",
    "f/../x",
    "f/..;a/x",
    "f/./x",
    "f/%2e%2e/x",
    "f/%2E/x",
    "f/.%2e/x",
    "f\\x",
    "f/%5cx",
    "f:x",
    "f/%3ax",
    "https://evil.example/x",
    "f/%00x",
    "f/%0ax",
    "f/x\u0007",
    "f/%c2%85x",
    "f/%zz",
    "f/%e0%80",
  ]) {
    assert.deepEqual(await relay.request({ method: "GET", path, framed: null }), { why: "refused" }, path);
    const s = sink();
    relay.subscribe({ path, framed: null }, s);
    await tick();
    assert.deepEqual(s.ends, ["refused"], path);
  }
  assert.equal(f.calls.length, 0);
  // A colon or an encoded slash in the query is the query's.
  for (const path of ["f/1/board?at=10:30", "f/1/board?p=a%2Fb", "f/1/x.json"]) {
    assert.equal(checkedPath(path), path);
  }
  // A framed version outside its grammar, a method the relay does not
  // send and a body that is not JSON data are refused alike.
  assert.deepEqual(await relay.request({ method: "GET", path: "x", framed: "../1" }), { why: "refused" });
  assert.deepEqual(await relay.request({ method: "TRACE", path: "x", framed: null }), { why: "refused" });
  assert.deepEqual(await relay.request({ method: "POST", path: "x", body: 1n, framed: null }), { why: "refused" });
  assert.equal(f.calls.length, 0);
});

test("the path check holds for every string: what it takes decodes once to a plain relative path", () => {
  // A pinned, seeded generator over the characters that matter, so the
  // run is the same on every machine. Departure from R13
  // (docs/architecture.md): 4000 cases on every run, no larger release run.
  let seed = 2586;
  const rnd = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed % n;
  };
  const parts = ["a", "Z", "0", "/", ".", "..", "%2e", "%2E", "%2f", "%5c", "%3a", "%00", "%0a", "%7f", "%c2%85", "%25", ":", "\\", "?", ";", "-", "_", "~", "%41", "é", " ", "#"];
  for (let i = 0; i < 4000; i++) {
    let p = "";
    const n = 1 + rnd(9);
    for (let j = 0; j < n; j++) p += parts[rnd(parts.length)];
    const got = checkedPath(p);
    if (got === null) continue;
    assert.equal(got, p);
    const q = p.indexOf("?");
    const head = q < 0 ? p : p.slice(0, q);
    const decoded = decodeURIComponent(head);
    assert.ok(!decoded.startsWith("/"), p);
    assert.ok(!/[\\:]/.test(decoded), p);
    assert.ok(!/[\u0000-\u001f\u007f-\u009f]/.test(decodeURIComponent(p)), p);
    for (const seg of decoded.split("/")) {
      const name = seg.split(";")[0];
      assert.ok(name !== "." && name !== "..", p);
    }
  }
});

test("a subscribe opens the annex's stream and passes each event, then one end", async () => {
  const s0 = streamed();
  const f = fakeFetch(() => s0.response);
  const relay = relayOf("obeya", f.fetch);
  const s = sink();
  const stop = relay.subscribe({ path: "f/1/live", framed: "2.0.0" }, s);
  assert.equal(typeof stop, "function");
  await tick();
  const c = f.calls[0];
  assert.equal(c.url, "/relay/obeya/f/1/live");
  assert.equal(c.method, "GET");
  assert.equal(c.credentials, "same-origin");
  assert.deepEqual(c.headers, { accept: "text/event-stream", "x-industry-relay": "call", "x-industry-framed": "2.0.0" });
  s0.send("event: board\ndata: {\"n\":1}\n\n: keep\n\nda");
  s0.send("ta: two\ndata: lines\n\nevent: x.y\r\ndata:\r\n\r\n");
  s0.close();
  for (let i = 0; i < 10; i++) await tick();
  assert.deepEqual(s.events, [
    ["board", '{"n":1}'],
    ["message", "two\nlines"],
    ["x.y", ""],
  ]);
  assert.deepEqual(s.ends, ["lost"]);
});

test("a subscribe ends by the relay's word, by the annex's refusal, and down when it cannot be reached", async () => {
  const cases = [
    [() => said(409, "reload"), "reload"],
    [() => said(401, "refused"), "refused"],
    [() => said(502, "down"), "down"],
    [() => json(403, { title: "no" }), "refused"],
    [() => json(404, { title: "no" }), "refused"],
    [() => json(503, { title: "no" }), "down"],
    [() => json(200, { not: "a stream" }), "failed"],
    // A success that is not 200, or a redirect, is no stream either.
    [() => new Response(null, { status: 204 }), "failed"],
    [() => json(299, {}), "failed"],
    [() => new Response(null, { status: 304 }), "failed"],
    [async () => {
      throw new TypeError("network");
    }, "down"],
  ];
  for (const [answer, why] of cases) {
    const s = sink();
    relayOf("obeya", fakeFetch(answer).fetch).subscribe({ path: "f/1/live", framed: null }, s);
    for (let i = 0; i < 5; i++) await tick();
    assert.deepEqual(s.ends, [why], why);
    assert.deepEqual(s.events, []);
  }
  assert.equal(endOf(401), "refused");
  assert.equal(endOf(500), "down");
  assert.equal(endOf(204), "failed");
  assert.equal(endOf(302), "failed");
});

test("a stream that breaks is lost; a stop aborts the fetch and ends nothing more", async () => {
  const s1 = streamed();
  const broke = sink();
  relayOf("obeya", fakeFetch(() => s1.response).fetch).subscribe({ path: "f/1/live", framed: null }, broke);
  await tick();
  s1.send("data: one\n\n");
  s1.fail();
  for (let i = 0; i < 10; i++) await tick();
  assert.deepEqual(broke.events, [["message", "one"]]);
  assert.deepEqual(broke.ends, ["lost"]);

  const s2 = streamed();
  const f = fakeFetch(() => s2.response);
  const kept = sink();
  const stop = relayOf("obeya", f.fetch).subscribe({ path: "f/1/live", framed: null }, kept);
  await tick();
  stop();
  assert.equal(f.calls[0].signal.aborted, true);
  s2.send("data: late\n\n");
  for (let i = 0; i < 10; i++) await tick();
  assert.deepEqual(kept.events, []);
  assert.deepEqual(kept.ends, []);
});

test("the event reader keeps names, ids and comments to the stream's rules", () => {
  const got = [];
  const read = sseReader((name, data) => got.push([name, data]));
  read("id: 4\nevent: a\ndata: x\n");
  read("\nretry: 10\n\nevent: only-a-name\n\ndata: y\n\n");
  assert.deepEqual(got, [
    ["a", "x"],
    ["message", "y"],
  ]);
});

test("install hands each framed annex view a relay and nothing else: no session, no key, no cookie", async () => {
  const f = fakeFetch(() => json(200, { ok: true }));
  // Stand-ins for the elements as the page holds them, with the
  // attributes the shell sets.
  const make = (attrs) => ({
    attrs,
    getAttribute: (n) => (n in attrs ? attrs[n] : null),
    relay: null,
  });
  const room = make({ name: "room", src: "https://obeya-view.example.org/plugin/room/dist/view/index.html", "data-annex": "obeya", view: "room", theme: "beesknees26", locale: "en" });
  const bad = make({ name: "x", src: "https://x", "data-annex": "Not An Annex" });
  const none = make({ name: "y", src: "https://y" });
  const doc = { querySelectorAll: (sel) => (sel === "tehas-plugin-view" ? [room, bad, none] : []) };
  await install(doc, { fetch: f.fetch, defined: async () => {} });
  assert.equal(bad.relay, null);
  assert.equal(none.relay, null);
  assert.deepEqual(Object.keys(room.relay).sort(), ["request", "subscribe"]);
  assert.ok(Object.values(room.relay).every((v) => typeof v === "function"));
  // What the page gives the element holds no credential, and neither do
  // the attributes it set.
  const handed = JSON.stringify({ attrs: room.attrs, relay: Object.keys(room.relay) });
  for (const secret of ["session", "key", "cookie", "token", "authorization"]) {
    assert.ok(!handed.toLowerCase().includes(secret), secret);
  }
  await room.relay.request({ method: "GET", path: "f/1/board", framed: null });
  const sent = f.calls[0];
  assert.equal(sent.url, "/relay/obeya/f/1/board");
  // The browser sends the person's cookie on its own, same origin only;
  // the relay names no credential of its own.
  assert.equal(sent.credentials, "same-origin");
  for (const h of Object.keys(sent.headers)) {
    assert.ok(!/session|key|cookie|authorization/i.test(h), h);
  }
  assert.equal(sent.headers["x-industry-relay"], "call");
});

// A stand-in for a page with one framed view of `annex` at `src`: the
// element's reload press as tehas v2.1.0 makes it (a cancelable event that
// bubbles to the page; uncancelled, the frame is built again at the `src`
// the element has), and a page load that draws the `src` the server names
// now.
function pageWith(annex, src, servedNow) {
  const listeners = [];
  const el = {
    attrs: { "data-annex": annex, src },
    getAttribute: (n) => el.attrs[n] ?? null,
    relay: null,
    framed: [src],
  };
  const doc = {
    querySelectorAll: (sel) => (sel === "tehas-plugin-view" ? [el] : []),
    addEventListener: (type, fn) => listeners.push([type, fn]),
  };
  const loads = [];
  const reload = () => {
    loads.push(servedNow);
    el.attrs.src = servedNow;
    el.framed.push(servedNow);
  };
  const press = () => {
    let cancelled = false;
    const e = { type: RELOAD_EVENT, target: el, preventDefault: () => (cancelled = true) };
    for (const [type, fn] of listeners) if (type === RELOAD_EVENT) fn(e);
    if (!cancelled) el.framed.push(el.attrs.src);
    return cancelled;
  };
  return { el, doc, loads, reload, press };
}

test("a reload press reaches the version served now, not the one the view was framed from", async () => {
  const old = "https://obeya-view.example.org/_v/0123456789abcdef/plugin/room/dist/view/index.html";
  const now = "https://obeya-view.example.org/_v/fedcba9876543210/plugin/room/dist/view/index.html";
  // Without the relay's hand, the element frames the old version again.
  const bare = pageWith("obeya", old, now);
  assert.equal(bare.press(), false);
  assert.deepEqual(bare.el.framed, [old, old]);
  // With it, the press loads the page again, which frames the new version.
  const p = pageWith("obeya", old, now);
  const f = fakeFetch(() => json(200, {}));
  await install(p.doc, { fetch: f.fetch, defined: async () => {}, reload: p.reload });
  assert.equal(p.press(), true);
  assert.deepEqual(p.loads, [now]);
  assert.deepEqual(p.el.framed, [old, now]);
  assert.equal(f.calls.length, 0);
});

test("a reload press of a view that names no annex is left to the element", async () => {
  const src = "https://x.example.org/_v/1/plugin/x/dist/view/index.html";
  for (const annex of [null, "Not An Annex"]) {
    const p = pageWith(annex, src, "https://x.example.org/_v/2/plugin/x/dist/view/index.html");
    await install(p.doc, { fetch: fakeFetch(() => json(200, {})).fetch, defined: async () => {}, reload: p.reload });
    assert.equal(p.press(), false);
    assert.deepEqual(p.loads, []);
  }
});
