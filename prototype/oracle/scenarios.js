// The industry prototype's scenarios: named walks and presses across the
// views, each acting as a person would and checking what the page shows,
// only through `p` (kit/types.js, Page). What the built pages serve today
// runs on both targets; what waits on the shell's move (#2098) or on a
// fixture part not wired yet stays `designed` with the reason it waits.

import { designed, scenario, traverse } from "./kit/scenario.js";

const view = (p) => p.d.getElementById("view");
const texts = (p, sel) => p.all(sel).map((e) => e.textContent.trim());

// Opens `route` from another view by the shell's top bar entry `label`,
// in the fixture's `sample` world when one is named.
async function byNav(p, check, from, label, route, sample) {
  await p.goto(from, sample);
  await p.press(".shell-nav a", label);
  await p.quiet();
  await p.drawn();
  check("the top bar's " + label + " leads to " + route, p.route() === route);
  const on = p.d.querySelector(".shell-nav a[aria-current=page]");
  check("the top bar marks " + label, !!on && on.textContent === label);
  if (route === "/") {
    // The home page's panels come from a read taken every half minute, so
    // a page still holding the server's cold note has simply not been
    // drawn yet. Give that draw its bounded chance; if it never comes,
    // say what the page holds rather than let the checks read a silence
    // as a verdict. The deadline is fixed and enforced: no absence waits
    // its way to a pass.
    const COLD = "has not been read yet";
    const FIRST_DRAW_MS = 80000;
    const region = () => p.d.querySelector("#usage-body");
    const notDrawn = () => {
      const e = region();
      if (!e) return true;
      return (e.textContent || "").includes(COLD);
    };
    await p.until(() => !notDrawn(), FIRST_DRAW_MS);
    const e = region();
    const seen = e ? (e.textContent || "").replace(/\s+/g, " ").trim().slice(0, 200) : "no #usage-body on the page";
    const boot = ((p.w && p.w.__bootErrors) || []).join(" | ") || "none";
    check("the usage panel is drawn by " + FIRST_DRAW_MS + " ms", !notDrawn());
    if (notDrawn()) check("the usage panel still holds: " + seen + " (boot errors: " + boot + ")", false);
  }
}

scenario("the landing page draws its panels, and Industry leads to it", async (p, check) => {
  await byNav(p, check, "/room", "Industry", "/");
  await p.find("main h2", "Pool main");
  const heads = texts(p, "main h2");
  for (const h of ["acme-web needs a look", "Pool main", "Pool spare", "Token use", "Line", "Liveness", "Millwright activity", "Achievements", "Endpoints", "Features", "Disk"]) {
    check("a panel is headed " + h, heads.includes(h));
  }
  check("the title is the host's name", p.d.title === "example.org");
  check("the top bar's tabs name the sections", texts(p, ".topbar .tabs .tab").includes("Liveness"));
  check("the links say Chat and Sign out", !!p.byText(".topbar .links a", "Chat") && !!p.byText(".topbar .links button", "Sign out"));
  check("a factory's problem is text, never markup", !!p.byText(".problem", "<script>alert(1)</script>") && !view(p).querySelector("script"));
  check("each factory row has its links", !!p.byText("td a", "tokens") && !!p.byText("td a", "Obeya ↗"));
});

// The bar offers Sign in only to a person not signed in (#2098).
scenario("sign-in draws its card, and Sign in leads to it", async (p, check) => {
  await byNav(p, check, "/", "Sign in", "/signin", "signed-out");
  await p.one(".signin-card");
  check("the title is the sign-in's", p.d.title === "Sign in · tehas industry");
  check("it says what signing in is for", !!p.byText(".signin-card p", "Sign in to see the factories and their work."));
  check("it has one button, Sign in with GitHub", p.all(".signin-card a").length === 1 && !!p.byText(".signin-button", "Sign in with GitHub"));
  check("signed out, the top bar names no factory", !texts(p, ".shell-nav a").some((t) => t.startsWith("acme-")));
  check("signed out, the top bar has no Releases and no New ticket", !texts(p, ".shell-nav a").some((t) => t === "Releases" || t === "New ticket"));
});

scenario("the chat draws its tabs, the talk and the queue, and Chat leads to it", async (p, check) => {
  await byNav(p, check, "/", "Chat", "/chat/acme-api");
  await p.find(".panel.chat h2", "Millwright");
  // The tabs ride the factory read, which answers alphabetically: the
  // first of them is open, as on the built page (#2285).
  check("a tab per factory, the first open", texts(p, ".topbar .tabs .tab").join(",") === "acme-api,acme-web" && p.d.querySelector(".tab[aria-selected=true]").dataset.factory === "acme-api");
  // The talk, waits and queue are read from the tab that has them.
  await p.press(".topbar .tabs .tab", "acme-web");
  // The tab's talk, waits, presence and queue ride its stream, a beat
  // after the press: wait for the stream's first line, then for the page
  // to settle.
  await p.find(".stream .msg");
  await p.quiet();
  check("a dot where millwright waits", !!p.d.querySelector('.tab[data-factory="acme-web"] .dot'));
  check("who is here", p.d.querySelector(".presence").textContent === "1 person here · you have control");
  // Three lines draw as messages; the fourth is a note (#2285: the build's
  // word for what the prototype once drew as a message).
  check("the lines are drawn, the question with its link", p.all(".stream .msg").length === 3 && !!p.byText(".msg.ask .btn", "Open #3 on GitHub ↗"));
  check("what waits has a button per choice", texts(p, ".waits .btn").join(",") === "Approve,Hold it");
  check("the queue is headed Queue", !!p.byText(".queue-panel h2", "Queue"));
  for (const l of ["Working on now: runs to its end, nothing here stops it", "Priority: goes next, ahead of everything", "Epics", "Bugs and chores (in no epic)"]) {
    check("the queue has " + l, texts(p, ".queue .label").includes(l));
  }
  check("the next line names #2", p.d.querySelector(".queue .next").textContent.startsWith("Next up when a slot frees: #2"));
  check("the box asks about the factory", p.d.querySelector(".compose textarea").placeholder === "Message millwright about " + p.d.querySelector(".tab[aria-selected=true]").dataset.factory);
});

scenario("a ticket draws its head, progress, chat and logbook, the queue being its way in", async (p, check) => {
  await p.goto("/chat");
  await p.find(".panel.chat h2", "Millwright");
  // The issue at work is in the working factory's queue: press its tab,
  // then the number, as a person who knows which queue to read does.
  await p.press(".topbar .tabs .tab", "acme-web");
  await p.press(".work a.num", "#1");
  await p.quiet();
  await p.find(".tk-head h1", "Add the snapshot");
  check("the head names the ticket and its state", p.d.querySelector(".tk-head h1").textContent === "#1 Add the snapshot" && p.d.querySelector(".tk-state").textContent === "In tehas:p-production"); // #2285: the raw word the build says
  check("the progress has six stages, Production now", texts(p, ".tk-st b").join(",") === "Idea,In line,Blueprint,Production,Review,Shipped" && p.d.querySelector(".tk-sn[aria-current=step] b").textContent === "Production");
  check("the chat is headed for #1", !!p.byText(".tk-chat h2", "Your chat about #1"));
  check("the logbook has its three entries", !!p.byText(".tk-logbook h2", "Logbook") && p.all(".tk-book > li").length === 3);
  check("the switch counts the logbook", !!p.byText(".tk-switch button", "Logbook (3)"));
  await p.press(".tk-hide", "Show status");
  check("Show status opens the box", !p.d.getElementById("tk-status").hidden && !!p.byText(".tk-hide", "Hide status"));
  await p.press(".tk-switch button", "Logbook");
  check("the switch shows the logbook", p.d.querySelector(".tk-grid").dataset.show === "logbook");
});

scenario("a factory's page draws its tokens and achievements, and acme-web leads to it", async (p, check) => {
  await byNav(p, check, "/", "acme-web", "/factory/acme-web");
  await p.find("h1.factory-name", "acme-web");
  check("the title is its tokens'", p.d.title === "acme-web tokens");
  check("a managed factory links its Milestones", !!p.byText(".lede a", "Milestones"));
  check("its panels are Token use and Achievements", texts(p, "main h2").join(",") === "Token use,Achievements");
  check("its achievements have no tabs", !p.d.querySelector(".ach-switch"));
  await p.goto("/factory/acme-api");
  check("the factory acme-api is drawn", !!(await p.find("h1.factory-name", "acme-api")));
  check("a factory with no milestones has no link to them", !p.byText(".lede a", "Milestones"));
});

scenario("the milestones draw the releases and the presses, and Milestones leads to them", async (p, check) => {
  await byNav(p, check, "/", "Milestones", "/factory/acme-web/milestones");
  await p.find("h1.factory-name", "Milestones");
  check("the target is said", p.d.getElementById("ms-target").textContent.startsWith("The factory works toward 0.10 Rohkea Karhu first"));
  check("Current and Next name their milestones", p.d.querySelector("#ms-current .panel-head span").textContent === "0.9 Ripeä Ilves" && p.d.querySelector("#ms-next .panel-head span").textContent === "0.10 Rohkea Karhu");
  check("a patch can be released", !!p.byText("#ms-current button.btn", "Release a patch (0.9.2)"));
  const minor = p.byText("#ms-next button.btn", "Release the minor (0.10.0)");
  check("the minor waits on its open issues", !!minor && minor.disabled && minor.title === "2 issues are still open");
  check("After next lists the backlog", !!p.byText("#ms-later h3", "Backlog: 0.11 Viisas Ilves"));
  check("an epic in no release can be pulled in", !!p.byText("#ms-epics button", "Pull in"));
  // An issue's number opens its ticket in the shell, and not at the old
  // address on the factory's own site, which only redirects there (#2098).
  const opens = (sel, n) => {
    const a = p.byText(sel + " a", "#" + n);
    return !!a && new RegExp("/f/acme-web/t/" + n + "$").test(a.getAttribute("href"));
  };
  check("an epic's number opens its ticket in the shell", opens("#ms-next .ms-list", 1));
  check("an epic in no release opens its ticket in the shell", opens("#ms-epics .ms-list", 40));
  await p.press("#ms-current button.btn", "Release a patch");
  await p.quiet();
  check("a press says what happened", !p.d.getElementById("ms-note").hidden);
});

scenario("the releases are read only, and Releases leads to them", async (p, check) => {
  // The Releases view is the dashboard's frame: the bar's entry leads to
  // it, and like every frame it draws no bar of its own (#2098).
  await p.goto("/");
  await p.press(".shell-nav a", "Releases");
  await p.quiet();
  await p.drawn();
  check("the top bar's Releases leads to /factory/acme-web/releases", p.route() === "/factory/acme-web/releases");
  await p.find("h1.factory-name", "Releases");
  check("it is a frame and draws no bar", !p.d.querySelector(".shell-bar:not([hidden])"));
  check("it is headed acme-web · Releases", p.d.querySelector("h1.factory-name").textContent === "acme-web · Releases");
  check("it links the full view", !!p.byText("main p a", "Open the full view to plan and move work"));
  // No presses is a fact about the page the island drew: the release
  // progress comes from the same draw, so it must be on the page first, or
  // a page whose island never ran would pass with nothing on it.
  check("its releases are drawn", !!(await p.one(".ms-progress")));
  check("it has no presses", p.all("main button").length === 0);
});

designed("the wizard draws its dock, and New ticket leads to it", "the built wizard talks to the wizard server: the fixture stands in for its answers, #2095", async (p, check) => {
  await byNav(p, check, "/", "New ticket", "/wizard/acme-web");
  await p.find("#wizard #title", "New ticket");
  check("it greets with the drafts", !!p.byText("#log .b.bot", "Hi snap-person. You have 1 draft here."));
  check("the drafts are listed", !!p.byText("#log h2.sub", "Your drafts") && !!p.byText("#log .card-head b", "Dark mode for the dashboard"));
  check("a draft can be carried on or discarded", !!p.byText("#log button", "Carry on") && !!p.byText("#log button", "Discard"));
  check("the file bar waits for a review", p.d.getElementById("filebar").hidden);
  await p.press("#close", "Close");
  check("Close with no ticket asks nothing to keep", !!p.byText("#modal h2", "No ticket is open"));
});

scenario("the room's stub names Obeya's room, and Room leads to it", async (p, check) => {
  await byNav(p, check, "/", "Room", "/room");
  await p.find("main h2", "Obeya's room");
  check("it says the room is not available, plain", !!p.byText(".room-stub p", "not available"));
  const a = p.byText("main a", "Open Obeya's prototype");
  check("it links Obeya's prototype", !!a && a.href === "https://github.com/tehas-app/tehas-annex-obeya/blob/main/prototype/index.html");
  check("it holds nothing of the room", p.all(".room-stub button, .room-stub form, .room-stub textarea").length === 0);
});

// The bar is one order by number (spec 7.2.1, N2 and N3): the core's
// items in hundreds, a part's view slotted between them by its own number.
designed("a part's view at 350 sits between Chat and acme-web", "the fixture's part lists no view at 350: the built bar's order around the core's numbers is held by the workshop's tests of the shell's menu (#2227)", async (p, check) => {
  await p.goto("/", "part-350");
  await p.find("main h2", "Pool main");
  const bar = texts(p, ".shell-nav a");
  check("the part's view is drawn", bar.includes("Plant view"));
  check("it stands after Chat and before acme-web", bar.indexOf("Chat") < bar.indexOf("Plant view") && bar.indexOf("Plant view") < bar.indexOf("acme-web"));
  check("the bar reads Industry, Chat, Plant view, acme-web, Milestones, Room, Releases, New ticket", bar.join(",") === "Industry,Chat,Plant view,acme-web,Milestones,Room,Releases,New ticket");
  // Today's world, with no view at 350, keeps today's order.
  await p.goto("/");
  await p.find("main h2", "Pool main");
  check("the default bar keeps today's order", texts(p, ".shell-nav a").join(",") === "Industry,Chat,acme-web,Milestones,Room,Releases,New ticket");
});

scenario("walk: the landing page, a factory, its milestones, and back", async (p, check) => {
  await p.find("main h2", "Pool main");
  await p.press("td a", "tokens");
  await p.find("h1.factory-name", "acme-web");
  check("tokens opens the factory's page", p.route() === "/factory/acme-web");
  await p.press(".lede a", "Milestones");
  await p.find("h1.factory-name", "Milestones");
  check("Milestones opens its milestones", p.route() === "/factory/acme-web/milestones");
  await p.press("h1.factory-name a", "acme-web");
  await p.quiet();
  await p.find("h1.factory-name", "acme-web");
  check("the heading leads back to the factory", p.route() === "/factory/acme-web");
  await traverse(p, () => p.back());
  check("back shows the milestones again", !!(await p.find("h1.factory-name", "Milestones")) && p.route() === "/factory/acme-web/milestones");
  await traverse(p, () => p.back());
  await traverse(p, () => p.back());
  check("back again returns to the landing page", !!(await p.find("main h2", "Pool main")) && p.route() === "/");
});

scenario("walk: the chat, another tab, then a ticket at work", async (p, check) => {
  await p.goto("/chat");
  await p.find(".panel.chat h2", "Millwright");
  // The first tab of the read is open: the alphabetical one (#2285).
  check("the chat's address names its open tab", p.route() === "/chat/acme-api");
  await p.press(".topbar .tabs .tab", "acme-web");
  check("a tab is an address of its own", p.route() === "/chat/acme-web");
  await traverse(p, () => p.back());
  check("back returns to the first tab", p.d.querySelector(".tab[aria-selected=true]").dataset.factory === "acme-api");
  // The issue at work is in the working factory's queue: press its tab,
  // then the number, as a person who knows which queue to read does.
  await p.press(".topbar .tabs .tab", "acme-web");
  await p.press(".work a.num", "#1");
  await p.quiet();
  await p.find(".tk-head h1", "Add the snapshot");
  check("the issue at work opens its ticket page", p.route() === "/f/acme-web/t/1");
});

scenario("walk: signed out, every page is sign-in until you sign in", async (p, check) => {
  await p.goto("/", "signed-out");
  await p.one(".signin-card");
  check("the landing page's address shows sign-in", p.route() === "/" && p.d.title === "Sign in · tehas industry");
  check("the top bar names no one", p.d.getElementById("shell-user").textContent === "");
  check("the top bar names no factory", !texts(p, ".shell-nav a").some((t) => t.startsWith("acme-")));
  await p.goto("/chat", "signed-out");
  check("the chat's address shows sign-in too", !!(await p.one(".signin-card")));
  await p.goto("/", "signed-out");
  await p.one(".signin-card");
  await p.press(".signin-button", "Sign in with GitHub");
  await p.quiet();
  check("signing in carries the person onto the page", !!(await p.find("main h2", "Pool main")) && p.d.getElementById("shell-user").textContent.includes("snap-person"));
});

designed("walk: the landing page links Obeya on its own site", "Obeya is another service: this fixture does not stand it, so the walk into Obeya's own pages waits (#2098: the landing links there, and the room's stub is the shell's Room entry)", async (p, check) => {
  await p.find("main h2", "Pool main");
  const a = p.byText("td a", "Obeya ↗");
  check("the link goes to Obeya, on its own site", !!a && a.getAttribute("href").startsWith("http://obeya.example.org/f/acme-web/"));
  check("the row keeps its chat link", !!p.byText("td a", "chat"));
});

scenario("walk: an empty chat says so", async (p, check) => {
  await p.goto("/chat", "empty-chat");
  await p.find(".panel.chat h2", "Millwright");
  // The talk panel draws the stream and the waits together: its waits box
  // must be on the page before an empty stream means an empty chat.
  check("the talk panel is drawn", !!(await p.one(".waits-panel")));
  check("no line is drawn", p.all(".stream .msg").length === 0);
  check("nothing waits", p.d.querySelector(".waits-panel").hidden);
  // The queue island fills its lists when the queue arrives, a beat
  // after the page: the checks wait for it with `find`, as a person's
  // eyes do.
  for (const t of ["Nothing is running.", "No open epics.", "No open bugs or chores."]) check("the queue says " + t, !!(await p.find(".queue .empty", t)));
  check("nothing is marked to go next", !!(await p.find(".queue .next", "Nothing is marked to go next")) && p.d.querySelector(".queue .next").textContent === "Nothing is marked to go next: every lane is busy, or nothing can start.");
});

scenario("walk: industry's status not read yet", async (p, check) => {
  await p.goto("/", "unread");
  await p.find("#view h2", "Factories");
  check("the landing page says it waits for the status", !!p.byText(".lede", "Industry's status has not been read yet. It is read every 30 seconds."));
  check("the activity says it waits", !!p.byText(".activity .lede", "Millwright's memory has not been read yet."));
  check("the achievements say they wait", !!p.byText(".achievements .lede", "The achievements have not been read yet."));
});

designed("walk: a new ticket in the wizard, from the kind to filed", "the built wizard talks to the wizard server: the fixture stands in for its answers, #2095", async (p, check) => {
  await p.goto("/wizard/acme-web");
  await p.press("#log button", "Start a new ticket");
  await p.press("#log .chip", "Something new or better");
  check("the talk asks the first question", !!(await p.find("#log .b.bot", "What would you like it to do?")) && p.d.getElementById("pill").textContent === "Draft saved");
  p.type("#text", "Export the queue as CSV");
  await p.press("#send", "Send");
  check("the card names the ticket", !!(await p.find("#log .card-title", "Export the queue as CSV")));
  await p.press("#log .chip", "Review ticket");
  check("the review shows what would be filed", !!(await p.find("#log .b.bot", "This is exactly what would be filed.")) && !p.d.getElementById("filebar").hidden);
  await p.press("#file", "File it on GitHub");
  check("filed, it names the issue", !!(await p.find("#log .b.bot", "Filed as #42. Nothing is being worked on yet.")));
});

// The person scenarios below run on the prototype and on the built pages:
// they press and type, and check what the page shows, at the page's own
// parts. They name no shell member and no address, which the pages take
// with #2098.

scenario("a person sends a line and it joins the stream", async (p, check) => {
  await p.goto("/chat");
  await p.find(".panel.chat h2", "Millwright");
  await p.press(".topbar .tabs .tab", "acme-web");
  const words = "hello from the oracle";
  p.type(".compose textarea", words);
  await p.press(".compose button", "Send");
  // The stream container, by its parts' words: the prototype draws a
  // line as `.msg` and today's build as `.note`, which the shell's move
  // settles; the words are the check meanwhile.
  check("the line is in the stream", !!(await p.find(".stream", words)));
  check("the box is empty again", (p.d.querySelector(".compose textarea").value || "") === "");
});

scenario("a person moves the chat to another factory and back", async (p, check) => {
  await p.goto("/chat");
  await p.find(".panel.chat h2", "Millwright");
  await p.press(".topbar .tabs .tab", "acme-web");
  check("the other factory's tab is the open one", p.d.querySelector(".tab[aria-selected=true]").dataset.factory === "acme-web");
  check("its line is drawn", !!(await p.find(".stream", "hello from the snapshot")));
  await p.press(".topbar .tabs .tab", "acme-api");
  check("its queue says nothing is running", !!(await p.find(".now .empty", "Nothing is running.")));
  check("its tab is open", p.d.querySelector(".tab[aria-selected=true]").dataset.factory === "acme-api");
});

scenario("a person opens the ticket at work from the queue", async (p, check) => {
  await p.goto("/chat");
  await p.find(".panel.chat h2", "Millwright");
  // The tab whose queue the person reads: the working factory, opened
  // as the tabs are pressed, so both targets show the same queue.
  await p.press(".topbar .tabs .tab", "acme-web");
  await p.press(".work a.num", "#1");
  check("the ticket page shows its head", !!(await p.find(".tk-head h1", "Add the snapshot")));
  // The stage strip, not `.tk-state`: the prototype says "In production"
  // there and industry really says "In tehas:p-production", as its own
  // samples show. The strip names the same stage on both targets, and
  // the shell's move settles the state word; #2095 records it.
  check("the stage strip says Production", !!(await p.find(".tk-st", "Production")));
});

scenario("a person reads a factory's page and its milestones", async (p, check) => {
  await p.goto("/");
  await p.find(".panel-head h2", "Pool main");
  await p.press("td a", "tokens");
  check("the factory's page shows its name", !!(await p.find("h1", "acme-web")));
  await p.press(".lede a", "Milestones");
  check("the milestones draw", !!(await p.find("h1", "Milestones")));
  check("the target is said", !!(await p.find("#ms-target", "0.10")));
  await p.press("h1 a", "acme-web");
  check("the heading leads back to the factory", !!(await p.find("h1", "acme-web")));
});
