// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// Module hooks for driver-built.js: each page the driver opens imports the
// page's modules afresh, as a browser does on each load. A page's modules
// may keep state per page (its owner, its stores, the elements it defines
// on the window that is there when they load), so a page must not share
// them with the page before it. A module imported with `?oracle-page=<n>`
// passes that mark on to every module of the repository it imports.
//
// The kit sits at prototype/oracle/kit/, so the repository is three folders
// up. The oracle's own folder and node_modules are never marked.

const ROOT = new URL("../../../", import.meta.url).href;
const ORACLE = new URL("../", import.meta.url).href;

export async function resolve(specifier, context, next) {
  const r = await next(specifier, context);
  const parent = context.parentURL ? new URL(context.parentURL) : null;
  const mark = parent && parent.searchParams.get("oracle-page");
  if (mark && r.url.startsWith(ROOT) && !r.url.startsWith(ORACLE) && !r.url.includes("/node_modules/") && !r.url.includes("?")) {
    return { ...r, url: r.url + "?oracle-page=" + mark };
  }
  return r;
}
