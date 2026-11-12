// The Milestones view: the current and the next milestone side by side, the
// open epics in neither, and the presses. The server decides what may be
// pressed; this only draws what it says. Every text goes in by textContent.

import { Kit } from "./kit.js";

(function () {
  const main = /** @type {HTMLElement | null} */ (document.querySelector("main.milestones"));
  if (!main) return;
  const factory = main.dataset.factory;
  const origin = main.dataset.origin || "";
  const base = "/factory/" + encodeURIComponent(factory) + "/milestones";
  const note = document.getElementById("ms-note");
  let repo = "";

  // Elements come from kit.js, loaded first.
  const { el } = Kit;

  function issueLink(n, title) {
    const li = el("li");
    const a = el("a", { text: "#" + n });
    // The ticket page on the factory's own site, which links on to GitHub;
    // GitHub itself when the page does not know the factory's site.
    a.href = origin
      ? origin + "/host/ticket/" + n
      : "https://github.com/" + repo + "/issues/" + n;
    a.rel = "noopener";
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
      say(r.ok ? v.said : v.error || "The press failed (" + r.status + ").", !r.ok);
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

  function milestone(id, m, view, which) {
    const section = document.getElementById(id);
    const head = section.querySelector(".panel-head span");
    const body = section.querySelector(".pad");
    body.replaceChildren();
    if (!m) {
      head.textContent = "";
      body.append(el("p", { class: "quiet", text: "Not made yet. Industry makes it on its next pass." }));
      return;
    }
    head.textContent = m.title;
    body.append(progress(m));
    if (m.epics.length) {
      const ul = el("ul", { class: "ms-list" });
      m.epics.forEach((e) => ul.append(issueLink(e.number, e.title)));
      body.append(el("h3", { text: "Epics" }), ul);
    }
    const btns = el("div", { class: "btns" });
    const b = view.buttons;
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
          press({ action: "patch" }, btn);
        }
      });
      btns.append(btn);
    }
    if (which === "next" && b.minor) {
      const major = b.minor.split(".")[0] !== (view.latest || "").split(".")[0];
      const btn = el("button", { class: "btn", text: (major ? "Release the major (" : "Release the minor (") + b.minor + ")" });
      btn.type = "button";
      if (m.open_issues > 0) {
        btn.disabled = true;
        btn.title = m.open_issues + " issues are still open";
      }
      btn.addEventListener("click", () => {
        if (confirm("Open a pull request that bumps the version to " + b.minor + "?")) {
          press({ action: "release" }, btn);
        }
      });
      btns.append(btn);
    }
    if (which === "next" && b.major) {
      const btn = el("button", { class: "btn", text: "Make it a major" });
      btn.type = "button";
      btn.addEventListener("click", () => {
        if (confirm("Make the next milestone the major " + b.major + "? It is released as " + b.major + ".")) {
          press({ action: "major", confirm: b.major }, btn);
        }
      });
      btns.append(btn);
    }
    if (btns.children.length) body.append(btns);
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
      const btns = el("span", { class: "btns" });
      [["current", view.current], ["next", view.next]].forEach(([into, m]) => {
        if (!m) return;
        const btn = el("button", { class: "btn", text: "Pull in to " + m.version });
        btn.type = "button";
        btn.addEventListener("click", () => press({ action: "pull", epic: e.number, into: into }, btn));
        btns.append(btn);
      });
      li.append(btns);
      ul.append(li);
    });
    body.append(ul);
  }

  async function load() {
    let v;
    try {
      const r = await fetch(base + ".json");
      v = await r.json();
    } catch (e) {
      return;
    }
    if (v.error) {
      say(v.error, true);
      return;
    }
    const view = v.view;
    repo = view.repo;
    if (view.note) say(view.note, false);
    if (view.pending) {
      say("Release " + view.pending.version + " waits on pull request #" + view.pending.pull +
        ", pressed by " + view.pending.pressed_by + ". Industry tags it once it is merged.", false);
    }
    milestone("ms-current", view.current, view, "current");
    milestone("ms-next", view.next, view, "next");
    epics(view);
  }

  load();
  setInterval(load, 60000);
})();
