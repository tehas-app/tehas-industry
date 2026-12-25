// The Milestones view: what the factory works toward, the current and the
// next milestone side by side, the backlog and any other open one after
// next, the open epics in none, and the presses. The server decides what may be pressed; this only draws what
// it says. Every text goes in by textContent.

import { Kit } from "./kit.js";

(function () {
  const main = /** @type {HTMLElement | null} */ (document.querySelector("main.milestones"));
  if (!main) return;
  const factory = main.dataset.factory;
  // Where the factory's tickets open in the shell, without the number
  // (#2098); empty where they have no page there.
  const tickets = main.dataset.tickets || "";
  // In the dashboard's dock: read-only, and links leave the frame.
  const frame = main.dataset.frame === "1";
  // The adapter's name as the server writes it on the page.
  const adapter = document.body.dataset.adapter;
  const base = "/factory/" + encodeURIComponent(factory) + "/milestones";
  const read = frame ? "/factory/" + encodeURIComponent(factory) + "/releases.json" : base + ".json";
  const note = document.getElementById("ms-note");
  let repo = "";

  // Elements come from kit.js, loaded first.
  const { el } = Kit;

  function issueLink(n, title) {
    const li = el("li");
    const a = el("a", { text: "#" + n });
    // The ticket's page in the shell, which links on to GitHub; GitHub
    // itself where the ticket has no page there.
    a.href = tickets
      ? tickets + n
      : "https://github.com/" + repo + "/issues/" + n;
    a.rel = "noopener";
    if (frame) a.target = "_blank";
    li.append(a, " ", title);
    return li;
  }

  function say(text, bad) {
    note.hidden = !text;
    note.textContent = text || "";
    note.classList.toggle("bad", !!bad);
  }

  // A press greys every release button out until the page is read again,
  // and the one pressed turns (theme-industry.css).
  async function press(body, button) {
    const buttons = /** @type {NodeListOf<HTMLButtonElement>} */ (document.querySelectorAll("button.btn"));
    const was = [...buttons].map((b) => /** @type {[HTMLButtonElement, boolean]} */ ([b, b.disabled]));
    for (const [b] of was) b.disabled = true;
    if (button) button.setAttribute("aria-busy", "true");
    try {
      const r = await fetch(base, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      const v = await r.json().catch(() => ({}));
      say(r.ok ? v.said : v.title || "The press failed (" + r.status + ").", !r.ok);
    } catch (e) {
      say("The press did not reach the server.", true);
    }
    await load();
    // A read that failed left the old buttons: they come back as they were.
    for (const [b, off] of was) b.disabled = off;
    if (button) button.removeAttribute("aria-busy");
  }

  function progress(m) {
    const all = m.open_issues + m.closed_issues;
    const wrap = el("div", { class: "ms-progress" });
    const bar = el("progress");
    bar.max = Math.max(all, 1);
    bar.value = m.closed_issues;
    wrap.append(bar, el("span", { text: m.closed_issues + " of " + all + " closed" }));
    return wrap;
  }

  // Every open milestone an epic can go to, in version order.
  function open(view) {
    return [view.current, view.next, ...view.later, view.backlog].filter(Boolean);
  }

  // A picker of the open milestones but `from`, and a button that moves the
  // epic and its parts there.
  function mover(view, epic, from, label) {
    const to = open(view).filter((m) => m.number !== from);
    const wrap = el("span", { class: "btns" });
    if (!to.length || frame || view.hand) return wrap;
    const pick = /** @type {HTMLSelectElement} */ (el("select", { class: "ms-pick" }));
    pick.setAttribute("aria-label", label + " #" + epic + " to");
    to.forEach((m) => {
      const o = /** @type {HTMLOptionElement} */ (el("option", { text: m.title }));
      o.value = String(m.number);
      // The next release is where most epics go.
      o.selected = !!view.next && m.number === view.next.number;
      pick.append(o);
    });
    const btn = el("button", { class: "btn", text: label });
    btn.type = "button";
    btn.addEventListener("click", () =>
      press({ action: "pull", epic: epic, into: { milestone: Number(pick.value) } }, btn));
    wrap.append(pick, btn);
    return wrap;
  }

  function epicList(view, m) {
    const ul = el("ul", { class: "ms-list" });
    m.epics.forEach((e) => {
      const li = issueLink(e.number, e.title);
      li.append(mover(view, e.number, m.number, "Move"));
      ul.append(li);
    });
    return ul;
  }

  function milestone(id, m, view, which) {
    const section = document.getElementById(id);
    const head = section.querySelector(".panel-head span");
    const body = section.querySelector(".pad");
    body.replaceChildren();
    if (!m) {
      head.textContent = "";
      // Before the first release no milestone is current: 0.1 is the next.
      const text = which === "current" && !view.latest
        ? "No release yet. The first release is the next milestone."
        : view.hand
          ? "No open milestone here."
          : "Not made yet. Industry makes it on its next pass.";
      body.append(el("p", { class: "quiet", text: text }));
      return;
    }
    head.textContent = m.title;
    body.append(progress(m));
    if (m.epics.length) {
      body.append(el("h3", { text: "Epics" }), epicList(view, m));
    }
    const btns = el("div", { class: "btns" });
    const b = view.buttons;
    if (which === "current" && view.own_releases) {
      body.append(el("p", { class: "quiet", text: "The project makes its own releases. The milestones follow its tags." }));
    }
    if (which === "current" && b.patch) {
      body.append(el("h3", { text: "A patch would release" }));
      if (view.patch_holds.length) {
        const ul = el("ul", { class: "ms-list" });
        view.patch_holds.forEach((r) => ul.append(issueLink(r.number, r.title)));
        body.append(ul);
      } else {
        body.append(el("p", { class: "quiet", text: "Nothing closed since the last release." }));
      }
      const btn = el("button", { class: "btn", text: "Release a patch (" + b.patch + ")" });
      btn.type = "button";
      btn.addEventListener("click", () => {
        if (confirm("Open a pull request that bumps the version to " + b.patch + "?")) {
          press({ action: "patch", version: b.patch }, btn);
        }
      });
      btns.append(btn);
    }
    if (which === "next" && b.minor) {
      const btn = el("button", { class: "btn", text: "Release the minor (" + b.minor + ")" });
      btn.type = "button";
      if (m.open_issues > 0) {
        btn.disabled = true;
        btn.title = m.open_issues + " issues are still open";
      }
      btn.addEventListener("click", () => {
        if (confirm("Open a pull request that bumps the version to " + b.minor + "?")) {
          press({ action: "release", version: b.minor }, btn);
        }
      });
      btns.append(btn);
    }
    if (btns.children.length) body.append(btns);
  }

  // What the factory works toward. The queue takes release work first and
  // fills free lanes with the rest, so this never says the rest waits.
  function target(view) {
    const p = document.getElementById("ms-target");
    p.hidden = false;
    p.textContent = view.target
      ? "The factory works toward " + view.target +
        " first, then each release after it in order. Other work fills any lane left free."
      : "No release has open work: the factory takes work in the queue's order.";
  }

  // The backlog, then any other open milestone after next. Kept by
  // industry, those others are no slot: industry leaves them alone, and a
  // person may drop one that holds nothing.
  function later(view) {
    const body = document.querySelector("#ms-later .pad");
    body.replaceChildren();
    if (view.hand) {
      body.append(el("p", { class: "quiet", text: "A person keeps these milestones by hand, on " + adapter + "." }));
    }
    if (!view.later.length && !view.backlog) {
      body.append(el("p", { class: "quiet", text: "No other milestone is open." }));
    }
    const shown = view.backlog ? [...view.later, view.backlog] : view.later;
    shown.forEach((m) => {
      const backlog = m === view.backlog;
      const box = el("div", { class: "ms-later" });
      box.append(el("h3", { text: (backlog ? "Backlog: " : "") + m.title }), progress(m));
      if (!backlog && !view.hand) {
        box.append(el("p", { class: "quiet", text: "No slot: it sits between next and the backlog, and industry leaves it alone." }));
      }
      if (m.epics.length) box.append(epicList(view, m));
      if (!backlog && !view.hand && !frame && m.open_issues + m.closed_issues === 0) {
        const btn = el("button", { class: "btn", text: "Drop it" });
        btn.type = "button";
        btn.addEventListener("click", () => {
          if (confirm("Drop " + m.title + "? It is closed on " + adapter + ".")) {
            press({ action: "drop", milestone: m.number }, btn);
          }
        });
        const btns = el("div", { class: "btns" });
        btns.append(btn);
        box.append(btns);
      }
      body.append(box);
    });
  }

  function epics(view) {
    const body = document.querySelector("#ms-epics .pad");
    body.replaceChildren();
    if (!view.epics.length) {
      body.append(el("p", { class: "quiet", text: "Every open epic is in a milestone." }));
      return;
    }
    const ul = el("ul", { class: "ms-list" });
    view.epics.forEach((e) => {
      const li = issueLink(e.number, e.title);
      li.append(mover(view, e.number, 0, "Pull in"));
      ul.append(li);
    });
    body.append(ul);
  }

  async function load() {
    let v;
    try {
      const r = await fetch(read);
      v = await r.json();
    } catch (e) {
      return;
    }
    // A failed answer says why in one of two shapes: a refusal in the one
    // problem shape (#2093), whose reason is its `title`, or the older
    // `error` field. The page always says why it is empty.
    if (v.error || v.title || typeof v.status === "number") {
      say(v.title || v.error || "The server answered " + v.status + ".", true);
      return;
    }
    const view = v.view;
    repo = view.repo;
    if (view.pending) {
      say("Release " + view.pending.version + " waits on pull request #" + view.pending.pull +
        ", pressed by " + view.pending.pressed_by + ". Industry tags it once it is merged.", false);
    }
    target(view);
    milestone("ms-current", view.current, view, "current");
    milestone("ms-next", view.next, view, "next");
    later(view);
    epics(view);
  }

  load();
  setInterval(load, 60000);
})();
