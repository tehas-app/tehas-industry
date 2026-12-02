// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The types the kit's files and a product's scenarios share. Types only.

/**
 * The page a driver gives a scenario. Both drivers give the same members,
 * so a scenario runs unchanged on the prototype and on the built pages.
 * A scenario reads and presses only through it.
 *
 * @typedef {object} Page
 * @property {any} d                  the document in view
 * @property {any} w                  the window in view
 * @property {string[]} errors        the page's errors so far; any fails the scenario
 * @property {number} [heard]         when the page last heard from its server (built only)
 * @property {(sel: string) => any[]} all                     every element matching
 * @property {(sel: string, text: string) => any} byText      the first match whose text includes text
 * @property {(sel: string, text: string) => void} type       types text into the field at sel, as a person would
 * @property {() => string} route                             the view's address under the base: "/notes?x=1"
 * @property {(route: string, sample?: string) => Promise<void>} goto  a fresh page at an address, once drawn
 * @property {() => Promise<void>} reload                     reloads at the address, once drawn
 * @property {() => void} back                                the browser's back button
 * @property {() => void} forward                             the browser's forward button
 * @property {(ms: number) => Promise<void>} wait             a fixed wait, only for what must not happen
 * @property {<T>(cond: () => T, ms?: number) => Promise<T>} until  cond's value once truthy, or at the deadline
 * @property {() => Promise<void>} quiet                      once no call is out and nothing new was heard for a moment
 * @property {(sel: string, text?: string) => Promise<any>} press  presses the first enabled match, once the page is quiet
 * @property {(sel: string, text?: string) => Promise<any>} find   byText once it finds something
 * @property {(sel: string) => Promise<any>} one              the first element matching, once there is one
 * @property {() => Promise<boolean>} drawn                   once nothing is drawn as loading
 * @property {() => void} close                               closes the page
 */

/** @typedef {(what: string, ok: boolean) => void} Check */

/**
 * @typedef {object} Scenario
 * @property {string} name
 * @property {(p: Page & Record<string, any>, check: Check) => Promise<void>} run
 * @property {boolean} designed   shown in the prototype only, not run on the built target
 * @property {string} reason      why the built target differs; required when designed
 */

/**
 * The checked settings of oracle.config.js, paths made absolute.
 * @typedef {object} Config
 * @property {string} file
 * @property {string} dir
 * @property {string} prototype       the prototype's HTML file
 * @property {string} prototypeBase   the address the prototype is loaded at
 * @property {string} scenarios       the scenarios module
 * @property {string} busy            a selector that, while it matches, means "still loading"
 * @property {(w: any) => void} standIns   the product's own stand-ins, after the kit's
 * @property {(p: Page, target: string) => Record<string, any>} methods  the product's own page members
 * @property {undefined | ((name: string) => string)} sample  the prototype address's part that names a sample world
 * @property {null | {
 *   base: string,
 *   fixture: { command: string, args: string[], ready: RegExp, env: Record<string, string> },
 *   page: { module: string, export: string, start: (P: any, o: { window: any, document: any, fetch: typeof fetch }) => any },
 *   reset: null | { path: string, body: (sample?: string) => string | undefined },
 *   live: (url: string, accept: string) => boolean,
 * }} built
 * @property {null | {
 *   routes: [string, string][],
 *   shown: (page: any) => Promise<unknown>,
 *   checks: (kit: any) => Promise<void>,
 * }} browser
 */

export {};
