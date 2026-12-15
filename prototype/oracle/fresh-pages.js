// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The module hook of kit/fresh.js for the Interface's repository, where the
// pages' scripts are: a module imported with the kit's page mark passes it
// on to every module of that repository it imports. The kit marks only the
// modules of the repository it lies in. built-page.js registers this once,
// with that repository's root.

let root = "";

/** @param {{ root: string }} data */
export function initialize(data) {
  root = data.root;
}

export async function resolve(specifier, context, next) {
  const r = await next(specifier, context);
  const parent = context.parentURL ? new URL(context.parentURL) : null;
  const mark = parent && parent.searchParams.get("oracle-page");
  if (mark && r.url.startsWith(root) && !r.url.includes("?")) {
    return { ...r, url: r.url + "?oracle-page=" + mark };
  }
  return r;
}
