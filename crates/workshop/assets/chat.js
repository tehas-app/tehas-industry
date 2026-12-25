// The chat page: a tab per factory, its conversation on the left and its
// queue on the right. Everything shown comes from the server: the lines and
// the queue over one event stream per open tab, and a drag or a message is
// sent and then drawn from the server's answer, never from a guess.
//
// This is the page's controller. It lays out the page's three islands (the
// bar with the tabs, the conversation and the queue), reads the factories,
// follows the open tab's stream and the address bar, and writes what comes
// into the page store (industry-chat.state.js). The islands draw the store
// in Solid and post what a person does; text from GitHub or pi is bound as
// text there, so a title or a reply that holds markup is shown as that text.

import { Kit } from "./kit.js";
import "./industry-chat-bar.js";
import "./industry-chat-queue.js";
import "./industry-chat-talk.js";
import { resetPage } from "../../../vendor/tehas/host/fun/kit/state.js";
import { follow, provide, shows, useChat } from "./industry-chat.state.js";
import * as Talk from "./industry-chat-talk.model.js";
import { events, readFactories, readWaits, viewerId } from "./industry-chat.wire.js";

export const Chat = (() => {
  const { el } = Kit;
  // Said while the workshop does not know yet what the person may read.
  const ASKING = "Industry is still finding out which factories you may read. What is missing comes by itself.";
  const NONE = "There is no chat here that you may read.";
  const here = (name) => "The chat of " + name + " is here now. Press its tab to open it.";
  const ISLANDS = ["industry-chat-bar", "industry-chat-talk", "industry-chat-queue"];

  // Resolves when every island in `root` has drawn.
  function mounted(root) {
    const drawn = () => ISLANDS.every((name) => root.querySelector(name + "[data-tehas-mounted]"));
    if (drawn()) return Promise.resolve();
    return new Promise((resolve) => {
      const watch = new MutationObserver(() => {
        if (!drawn()) return;
        watch.disconnect();
        resolve(undefined);
      });
      watch.observe(root, { subtree: true, attributes: true, attributeFilter: ["data-tehas-mounted"] });
    });
  }

  // An island's element, laid out as its children (kit.css) until it draws.
  function island(name, attrs) {
    const e = document.createElement(name);
    e.setAttribute("data-tehas-island", "contents");
    for (const [k, v] of Object.entries(attrs)) if (v) e.setAttribute(k, v);
    return e;
  }

  function start(env) {
    const root = env.root;
    const host = env.location.host;
    // chat.<domain>: the other names are under the same domain.
    const domain = host.split(".").slice(1).join(".");
    const me = viewerId(env.session);
    // Who is signed in, as the server wrote it into the page.
    const login = (root.getAttribute && root.getAttribute("data-login")) || "";

    // The page's state starts anew with each start.
    resetPage();
    provide({ env, me });
    const chat = useChat();
    const { state, actions } = chat;

    const bar = island("industry-chat-bar", { domain, login });
    root.replaceChildren(
      el(
        "header",
        { class: "topbar" },
        el(
          "div",
          { class: "mark", title: (domain || host).replace(/:[0-9]+$/, "") },
          el("img", { src: "/favicon.svg", alt: "", width: 26, height: 26 }),
          el("img", { class: "wordmark", src: "/tehas-logotype.svg", alt: "tehas", width: 92, height: 26 }),
          el("small", { text: "industry" }),
        ),
        bar,
      ),
      el(
        "main",
        { class: "layout" },
        island("industry-chat-talk", {}),
        island("industry-chat-queue", {}),
      ),
    );

    // Whether the workshop is still finding out what the person may read.
    let asking = false;
    // The factories as last read: what the store is set to shows in it only
    // after the page's next turn.
    let listed = [];

    // Whether the person has begun something in the open tab: a press, a key or
    // the focus in the conversation's panel, the log scrolled up, or an item
    // being dragged. From then on the page does not change the tab by itself. A
    // focus counts only after a key or a press, so one that the page itself
    // sets does not. While no tab is open nothing counts.
    let acted = false;
    let begun = false;
    const touch = (e) => {
      if (state.current === null || (e.type === "wheel" && e.deltaY >= 0)) return;
      if (e.type !== "focusin") acted = true;
      const on = e.target instanceof Element && e.target.closest("industry-chat-talk");
      if (e.type === "dragstart" || (acted && on)) begun = true;
    };
    for (const type of ["pointerdown", "keydown", "click", "focusin", "wheel", "dragstart"]) {
      document.addEventListener(type, touch, { capture: true, passive: true });
    }
    // A text in the box counts however it came there, but for the one that
    // stood in it as the tab was opened: that was not written for this tab.
    const text = () => /** @type {HTMLTextAreaElement | null} */ (root.querySelector(".compose textarea"))?.value ?? "";
    let stood = "";
    const inUse = () => begun || text() !== stood;
    // The tab that the address names, once it was said to be there.
    let told = "";

    // Opens tab `name`, at line `seq` when one is given. A tab the person
    // opens adds an address to the history (`push`); an open the address
    // itself asked for (the first one at boot, back or forward, a pasted
    // link) only rewrites the address it is on, so back leaves in one step
    // and forward is kept.
    function open(name, seq, push) {
      try {
        env.local.setItem("tab", name);
      } catch (_) {
        // The last tab is a convenience; without storage the first one opens.
      }
      // The tab is an address the shell owns (spec 5's table, #2285's
      // trail): the path names the open factory, so an address copied or
      // reloaded comes back to this tab and not to the first one.
      try {
        const hash = seq ? Talk.hashOf(name, seq) : "";
        const to = "/chat/" + encodeURIComponent(name) + hash;
        if (push) window.history.pushState(null, "", to);
        else window.history.replaceState(null, "", to);
      } catch (_) {
        // A host that takes no path keeps the tab open all the same.
      }
      actions.opened(name, seq);
      if (asking) actions.note(ASKING);
      // A linked line is read from a little before it, however old it is.
      const from = seq ? "&after=" + Math.max(0, seq - Talk.CONTEXT - 1) : "&tail=" + Talk.SHOWN_MAX;
      follow(...events(me, name, from));
    }

    // A tab pressed in the bar.
    root.addEventListener("industry-chat-bar:open", (e) => open(/** @type {CustomEvent} */ (e).detail.name, undefined, true));

    // A choice whose message failed: the talk island asks what waits again,
    // and the page reads it, so the island reads nothing from the server.
    root.addEventListener("industry-chat-talk:stale", async () => {
      const keep = state.current;
      const rows = await readWaits(env, me, keep);
      if (rows && keep === state.current) actions.waits(rows);
    });

    // The list as it was read. What was listed stays while the workshop is
    // finding out again: a tab does not go for the length of a question.
    function take(got) {
      const had = got.asking ? listed.filter((f) => !got.list.some((g) => g.name === f.name)) : [];
      listed = [...got.list, ...had];
      if (had.length) listed.sort((a, b) => (a.name < b.name ? -1 : 1));
      actions.factories(listed);
      if (told && !listed.some((f) => f.name === told)) {
        actions.unnote(here(told));
        told = "";
      }
    }

    async function refreshDots() {
      try {
        const keep = state.current;
        const got = await readFactories(env, me);
        if (keep === state.current) take(got);
      } catch (_) {
        // The dots wait for the next read.
      }
    }

    const ready = (async () => {
      const drawn = mounted(root);
      let got;
      try {
        got = await readFactories(env, me);
      } catch (e) {
        actions.note("The factories could not be read. Reload the page to try again.");
        await drawn;
        return;
      }
      take(got);
      asking = got.asking;
      // The address first: a path under /chat/ names the tab to open
      // (the shell's own spelling for a tab, spec 5's table).
      const linked = Talk.target(env.location.hash);
      const named = tabOfPath(env.location.pathname);
      let kept = null;
      try {
        kept = env.local.getItem("tab");
      } catch (_) {
        kept = null;
      }
      const names = () => listed.map((f) => f.name);
      // The tab opened because the one the address names was not there.
      let instead = null;
      const openFirst = () => {
        const all = names();
        if (all.includes(linked.name)) open(linked.name, linked.seq);
        else if (all.includes(named)) open(named);
        else {
          instead = all.includes(kept) ? kept : all[0];
          stood = text();
          open(instead);
        }
      };
      // While something is not known the list is read again, first soon and
      // then as often as the dots.
      const lookAgain = async () => {
        try {
          const now = await readFactories(env, me);
          asking = now.asking;
          take(now);
          if (!asking) actions.unnote(ASKING);
          const all = names();
          const come = [linked.name, named].find((n) => n && n !== instead && all.includes(n));
          if (all.length > 0 && (state.current === null || (state.current === instead && come && !inUse()))) openFirst();
          else if (!all.length && !asking) actions.note(NONE);
          else if (come && come !== told && state.current === instead) {
            told = come;
            actions.note(here(come));
          }
        } catch (_) {
          // The next look reads it.
        }
        if (asking) env.later(lookAgain, 30000);
      };
      if (listed.length > 0) openFirst();
      else actions.note(asking ? ASKING : NONE);
      if (asking) env.later(lookAgain, 3000);
      env.every(refreshDots, 30000);
      // The address owns the tab the other way too: back and forward walk
      // the tabs the bar pushed (spec 5's table, #2285's trail).
      window.addEventListener("popstate", () => {
        const name = tabOfPath(env.location.pathname);
        if (names().includes(name) && name !== state.current) open(name);
      });
      // A link to a line of this page, followed or pasted in the address bar.
      env.onHash(() => {
        const t = Talk.target(env.location.hash);
        if (!names().includes(t.name)) return;
        if (t.name === state.current && t.seq !== null && shows(state, t.seq)) {
          actions.mark(t.seq);
          return;
        }
        if (t.name !== state.current || t.seq !== null) open(t.name, t.seq);
      });
      await drawn;
    })();

    return { ready };
  }

  // The tab a /chat/<name> path names, or "" when it names none. A
  // malformed escape (/chat/%) names no tab rather than stopping the page.
  function tabOfPath(pathname) {
    const m = /^\/chat\/([^/?]+)/.exec((pathname || "").replace(/^\/w(?=\/|$)/, ""));
    if (!m) return "";
    try {
      return decodeURIComponent(m[1]);
    } catch (_) {
      return "";
    }
  }

  const { WARNING, SHOWN_MAX, WAITS_HEAD, CHOICES, parseWaits, waitsOf, answerText } = Talk;
  return { start, WARNING, SHOWN_MAX, WAITS_HEAD, CHOICES, parseWaits, waitsOf, answerText };
})();

// Storage can be blocked, and then even reading the property throws.
function chatStorage(get) {
  try {
    const s = get();
    if (s) return s;
  } catch (_) {
    // Blocked: a stand-in that keeps nothing, so the page still works.
  }
  return { getItem: () => null, setItem: () => {} };
}

// The clipboard API is there only on https; elsewhere a selected field is
// copied the old way. The field is hidden by its class (chat.css).
function chatClipboard() {
  if (navigator.clipboard) return navigator.clipboard;
  return {
    writeText: async (text) => {
      const field = document.createElement("textarea");
      field.value = text;
      field.setAttribute("readonly", "");
      field.className = "copy-field";
      document.body.append(field);
      field.select();
      const done = document.execCommand("copy");
      field.remove();
      if (!done) throw new Error("not copied");
    },
  };
}

if (typeof document !== "undefined") {
  const app = document.getElementById("app");
  if (app && app.hasAttribute("data-start")) {
    Chat.start({
      root: app,
      fetch: window.fetch.bind(window),
      session: chatStorage(() => window.sessionStorage),
      local: chatStorage(() => window.localStorage),
      location: window.location,
      confirm: window.confirm.bind(window),
      every: window.setInterval.bind(window),
      later: window.setTimeout.bind(window),
      clipboard: chatClipboard(),
      onHash: (fn) => window.addEventListener("hashchange", fn),
      frame: window.requestAnimationFrame.bind(window),
    });
  }
}
