// The token panel, on the landing page and on a factory's page: redrawn from
// the usage.json beside the page, and a bar's detail by pointer, touch or
// keyboard. The server draws the panel, here and in the first page, so with
// no script it still shows and the switch still works.

const EVERY_MS = 30000;
// The server answers from memory, so no answer by now means none is coming.
// A host that dropped off the network sends no reset, and without this limit
// the old numbers would stay up with no note for as long as the browser waits.
const WAIT_MS = 10000;
const panel = document.getElementById("usage");
const body = document.getElementById("usage-body");
const offline = document.getElementById("usage-offline");
const base = location.pathname.replace(/\/$/, "");
const answerAt = `${base}/usage.json`;
// The block of tokens per second, a new one each second, apart from the
// 30-second redraw of the rest.
const liveAt = `${base}/live`;

function bars(span) {
  return [...span.querySelectorAll(".bar")];
}

function show(bar) {
  const span = bar.closest(".usage-span");
  const detail = span.querySelector(".usage-detail");
  for (const b of bars(span)) {
    b.classList.toggle("is-on", b === bar);
  }
  detail.textContent = bar.querySelector("title").textContent;
  detail.hidden = false;
}

// One tab stop per chart, and the arrows move within it.
function rove(span, bar) {
  for (const b of bars(span)) {
    b.setAttribute("tabindex", b === bar ? "0" : "-1");
  }
}

function setUp() {
  for (const span of body.querySelectorAll(".usage-span")) {
    rove(span, bars(span).at(-1));
  }
}

function barOf(event) {
  return event.target.closest?.(".bar");
}

function keyMove(event) {
  const bar = barOf(event);
  if (!bar) {
    return;
  }
  const all = bars(bar.closest(".usage-span"));
  const at = all.indexOf(bar);
  const to = {
    ArrowLeft: at - 1,
    ArrowRight: at + 1,
    Home: 0,
    End: all.length - 1,
  }[event.key];
  if (to === undefined) {
    return;
  }
  event.preventDefault();
  all[Math.max(0, Math.min(all.length - 1, to))].focus();
}

// A redraw replaces every node, so what the viewer chose is carried across.
function remember() {
  const focused = document.activeElement;
  return {
    span: body.querySelector("input[name=usage-span]:checked")?.value,
    open: [...body.querySelectorAll(".usage-table[open]")].map(
      (d) => d.closest(".usage-span").dataset.span,
    ),
    on: [...body.querySelectorAll(".bar.is-on")].map((b) => b.dataset.bar),
    focus: body.contains(focused)
      ? {
          bar: focused.dataset.bar,
          radio: focused.matches("input") ? focused.value : undefined,
          summary: focused.matches("summary")
            ? focused.closest(".usage-span").dataset.span
            : undefined,
        }
      : undefined,
  };
}

function restore(seen) {
  const radio = (value) => body.querySelector(`input[name=usage-span][value="${value}"]`);
  if (seen.span && radio(seen.span)) {
    radio(seen.span).checked = true;
  }
  const spans = [...body.querySelectorAll(".usage-span")];
  for (const span of spans) {
    const table = span.querySelector(".usage-table");
    if (table && seen.open.includes(span.dataset.span)) {
      table.open = true;
    }
    const on = bars(span).find((b) => seen.on.includes(b.dataset.bar));
    if (on) {
      show(on);
      rove(span, on);
    }
  }
  const focus = seen.focus;
  if (focus?.bar) {
    bars(body).find((b) => b.dataset.bar === focus.bar)?.focus();
  } else if (focus?.radio) {
    radio(focus.radio)?.focus();
  } else if (focus?.summary) {
    spans.find((s) => s.dataset.span === focus.summary)?.querySelector("summary")?.focus();
  }
}

async function redraw() {
  let answer;
  try {
    const response = await fetch(answerAt, {
      cache: "no-store",
      signal: AbortSignal.timeout(WAIT_MS),
    });
    answer = response.ok ? await response.json() : undefined;
  } catch {
    answer = undefined;
  }
  // What is on the page stops being current, and must not read as if it were.
  offline.hidden = typeof answer?.panel === "string";
  if (offline.hidden) {
    const seen = remember();
    body.innerHTML = answer.panel;
    setUp();
    restore(seen);
  }
}

// The 5-minute mean moves every AVERAGE_MS, the rest of the graph every
// second: a mean that changes each second reads as noise.
const AVERAGE_MS = 10000;
let averageAt = 0;

function swapGraph(graph, html) {
  const kept = graph.querySelector(".usage-avg");
  graph.innerHTML = html;
  const now = Date.now();
  if (kept && now - averageAt < AVERAGE_MS) {
    graph.querySelector(".usage-avg")?.replaceWith(kept);
  } else {
    averageAt = now;
  }
}

if (panel) {
  panel.addEventListener("pointerover", (e) => barOf(e) && show(barOf(e)));
  panel.addEventListener("click", (e) => barOf(e) && show(barOf(e)));
  panel.addEventListener("focusin", (e) => {
    const bar = barOf(e);
    if (bar) {
      show(bar);
      rove(bar.closest(".usage-span"), bar);
    }
  });
  panel.addEventListener("keydown", keyMove);
  setUp();
  setInterval(redraw, EVERY_MS);
  // EventSource connects again on its own when the stream drops.
  if (window.EventSource) {
    new EventSource(liveAt).addEventListener("second", (e) => {
      let data;
      try {
        data = JSON.parse(e.data);
      } catch {
        return;
      }
      const flight = document.getElementById("usage-flight");
      if (flight && typeof data.flight === "string") {
        flight.innerHTML = data.flight;
      }
      const graph = document.getElementById("usage-second");
      if (graph && typeof data.html === "string") {
        swapGraph(graph, data.html);
      }
    });
  }
}

// Millwright's activity, one view at a time: the whole industry's or one
// factory's. The server draws every view, so with no script they all show,
// one under the other.
const activity = document.getElementById("activity");

function chooseView() {
  const on = activity.querySelector("input[name=activity]:checked")?.value ?? "";
  for (const view of activity.querySelectorAll(".act-tab")) {
    view.hidden = view.dataset.tab !== on;
  }
}

if (activity?.querySelector(".act-switch")) {
  activity.classList.add("is-switched");
  activity.addEventListener("change", chooseView);
  chooseView();
}
