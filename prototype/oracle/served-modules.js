// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The module hook for the scripts of the built pages: a module at an http
// address is asked for there, as a browser does, and what it imports is found
// from that address. Each page runs its modules afresh, so the kit's page mark
// (kit/fresh.js) passes on to every module that a marked one imports. The mark
// is not part of the address that is asked. built-page.js registers this once.

/** What each address served, for the whole run. @type {Map<string, Promise<string>>} */
const served = new Map();

const isHttp = (url) => url.startsWith("http://");

export async function resolve(specifier, context, next) {
  const from = context.parentURL || "";
  if (!isHttp(specifier) && !isHttp(from)) return next(specifier, context);
  const url = new URL(specifier, isHttp(from) ? from : undefined);
  const mark = isHttp(from) && new URL(from).searchParams.get("oracle-page");
  if (mark) url.searchParams.set("oracle-page", mark);
  return { url: url.href, shortCircuit: true };
}

async function ask(url) {
  const r = await fetch(url);
  const type = r.headers.get("content-type") || "";
  if (!r.ok || !type.startsWith("text/javascript")) throw new Error(url + " is no script: " + r.status + " " + type);
  return r.text();
}

export async function load(url, context, next) {
  if (!isHttp(url)) return next(url, context);
  const at = new URL(url);
  at.searchParams.delete("oracle-page");
  if (!served.has(at.href)) served.set(at.href, ask(at.href));
  return { format: "module", source: await served.get(at.href), shortCircuit: true };
}
