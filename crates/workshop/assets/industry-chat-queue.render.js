// Draws the queue from the page store: what runs now, Priority, the epics
// and the bugs and chores. A drop posts the one move it makes and the queue
// greys out until the server says where the item went; the page draws that
// answer, never a guess.
import {
  For,
  Show,
  action,
  createMemo,
  createOptimistic,
  createSignal,
  flush,
  html,
} from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { view } from "../../../vendor/tehas/host/fun/kit/parts.js";
import { useChat, useEnv } from "./industry-chat.state.js";
import { isReader, reasonOf } from "./industry-chat-talk.model.js";
import { moveFor, queueView, takes } from "./industry-chat-queue.model.js";
import { post } from "./industry-chat.wire.js";

export const mount = view(() => {
  const { state, actions } = useChat();
  const { env, me } = useEnv();
  const reader = () => isReader(state.presence);
  const factory = () => state.factories.find((f) => f.name === state.current);
  const m = createMemo(() => queueView(state.q, state.activity, factory()));
  const [moving, setMoving] = createOptimistic(false);
  const [over, setOver] = createSignal(/** @type {string | null} */ (null));
  const blocked = () => reader() || moving();

  const move = action(async function* (m) {
    setMoving(true);
    const { status, answer } = yield post(env, me, state.current, "queue", m);
    if (status === 200 && answer.order) actions.queue(answer);
    else if (status === 423) actions.locked(answer.holder);
    else actions.note(reasonOf(answer, "The queue did not change."));
  });

  // Makes a row draggable as `d`. Anything can be dropped on the chat. The
  // drag is in the store at once, so the lists the pointer crosses next
  // read it.
  const grab = (d) => (e) => {
    e.stopPropagation();
    if (reader()) {
      e.preventDefault();
      return;
    }
    actions.drag({ key: d.key, kind: d.kind, n: d.n, from: d.from, fixed: d.fixed });
    flush();
    try {
      e.dataTransfer.setData("text/plain", "#" + d.n);
      e.dataTransfer.effectAllowed = "move";
    } catch (_) {
      // Some browsers start a drag only with data set; the drag works without.
    }
  };
  const drop = () => {
    actions.drag(null);
    setOver(null);
  };
  const dragging = (key) => state.dragged !== null && state.dragged.key === key;

  // The item the drop lands before, or null for the end. Priority wraps in
  // rows, the columns are one item wide.
  const before = (list, x, y) => {
    const rows = list.dataset.list === "prio";
    for (const item of list.querySelectorAll(":scope > .item:not(.dragging)")) {
      const r = item.getBoundingClientRect();
      const at = { n: Number(item.dataset.n), kind: item.dataset.kind };
      if (rows) {
        if (y < r.top || (y <= r.bottom && x < r.left + r.width / 2)) return at;
      } else if (y < r.top + r.height / 2) {
        return at;
      }
    }
    return null;
  };

  const on = (name) => ({
    over: (e) => {
      if (!takes(name, state.dragged, state.q, blocked())) return;
      e.preventDefault();
      setOver(name);
    },
    leave: (e) => {
      if (!e.currentTarget.contains(e.relatedTarget)) setOver(null);
    },
    drop: (e) => {
      setOver(null);
      const d = state.dragged;
      if (!takes(name, d, state.q, blocked())) return;
      e.preventDefault();
      move(moveFor(name, d, before(e.currentTarget, e.clientX, e.clientY), state.q));
      flush();
    },
  });

  const Num = (it) => html`<${Show}
    when=${() => it().href}
    fallback=${html`<span class="num">#${() => it().n}</span>`}
  ><a class="num" href=${() => it().href} target="_blank" rel="noopener">#${() => it().n}</a><//>`;

  const Pill = (it) => html`<${Show}
    when=${() => it().pill.href}
    fallback=${html`<span class="pill" data-state=${() => it().pill.kind} title=${() => it().pill.hint ?? undefined}>${() =>
      it().pill.text}</span>`}
  ><a
      class="pill"
      data-state=${() => it().pill.kind}
      title=${() => it().pill.hint ?? undefined}
      href=${() => it().pill.href}
      target="_blank"
      rel="noopener"
    >${() => it().pill.text}</a><//>`;

  const Meta = (it) => html`<${Show} when=${() => it().meta}><span class="meta">${() => it().meta}</span><//>`;

  // An item to drag: an epic or an issue, in a list.
  const Item = (it, part) => html`<div
    class=${() => "item" + (it().fixed ? " fixed" : "") + (part ? " part" : "") + (dragging(it().key) ? " dragging" : "")}
    data-kind=${() => it().kind}
    data-n=${() => it().n}
    data-from=${() => it().from}
    draggable=${() => (reader() ? "false" : "true")}
    onDragStart=${(e) => grab(it())(e)}
    onDragEnd=${drop}
  ><span class="grip" aria-hidden="true">⋮⋮</span>${Num(it)}<span class="title"><span class="title-text">${() =>
      it().title}</span>${Meta(it)}</span>${Pill(it)}<${Show} when=${() => it().parts}><div class="parts"><${For}
          each=${() => it().parts || []}
          keyed=${(p) => p.key}
        >${(p) => Item(p, true)}<//></div><//></div>`;

  // What runs now: no grip, no drop, no buttons, so nothing on the page
  // stops work part way and wastes it. It can only go to the chat.
  const Work = (it) => html`<div
    class=${() => "work" + (dragging(it().key) ? " dragging" : "")}
    data-n=${() => it().n}
    draggable=${() => (reader() ? "false" : "true")}
    onDragStart=${(e) => grab(it())(e)}
    onDragEnd=${drop}
  >${Num(it)}<span class="title"><span class="title-text">${() => it().title}</span>${Meta(it)}<span
        class="meta tokens"
        data-known=${() => (it().tokens.known ? "true" : "false")}
        title=${() => it().tokens.title ?? undefined}
      >${() => it().tokens.text}</span></span>${Pill(it)}</div>`;

  const List = (name, cls, empty) => {
    const h = on(name);
    return html`<div
      class=${() => cls + (over() === name && state.dragged ? " over" : "")}
      data-list=${name}
      onDragOver=${h.over}
      onDragLeave=${h.leave}
      onDrop=${h.drop}
    ><${For} each=${() => m()[name]} keyed=${(i) => i.key}>${(it) => Item(it, false)}<//><${Show}
        when=${() => empty && m().ready && m()[name].length === 0}
      ><p class="empty">${empty}</p><//></div>`;
  };

  return html`<section
    class=${() => "panel queue-panel" + (reader() ? " is-reader" : "")}
    aria-label="Queue"
    aria-busy=${() => (moving() ? "true" : undefined)}
  >
    <div class="panel-head">
      <h2>Queue</h2>
      <span>drag to reorder · nothing is created or closed here</span>
    </div>
    <div class="queue">
      <div>
        <p class="label">Working on now: runs to its end, nothing here stops it</p>
        <div class="now"><${For} each=${() => m().now} keyed=${(i) => i.key}>${Work}<//><${Show}
            when=${() => m().ready && m().now.length === 0}
          ><p class="empty">Nothing is running.</p><//></div>
      </div>
      <div>
        <p class="label">Priority: goes next, ahead of everything</p>
        ${List("prio", "prio list", null)}
      </div>
      <div class=${() => (m().paused ? "next is-paused" : "next")}><${For} each=${() => m().next}>${(run) =>
          run.b ? html`<b class=${run.warn ? "warn" : undefined}>${run.text}</b>` : run.text}<//></div>
      <div class="cols">
        <div>
          <p class="label">Epics</p>
          ${List("epics", "list", "No open epics.")}
        </div>
        <div>
          <p class="label">Bugs and chores (in no epic)</p>
          ${List("loose", "list", "No open bugs or chores.")}
        </div>
      </div>
    </div>
  </section>`;
});
