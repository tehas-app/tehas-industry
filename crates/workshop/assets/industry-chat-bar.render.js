// Draws the chat's bar from the page store: the tabs, with a dot where
// millwright waits, and the links to the landing page and the open
// factory's dashboard.
import { For, Show, createMemo, html } from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { view } from "../../../vendor/tehas/host/fun/kit/parts.js";
import { useChat } from "./industry-chat.state.js";
import { barView } from "./industry-chat-bar.model.js";

export const mount = view((props, ctx) => {
  const { state } = useChat();
  const m = createMemo(() => barView(state.factories, state.current, /** @type {string | undefined} */ (props.domain), /** @type {string | undefined} */ (props.login)));
  return html`<nav class="tabs" role="tablist" aria-label="Factories">
      <${For} each=${() => m().tabs} keyed=${(t) => t.name}>${(tab) =>
        html`<button
          class="tab"
          type="button"
          role="tab"
          data-factory=${() => tab().name}
          aria-selected=${() => (tab().on ? "true" : "false")}
          onClick=${() => ctx.emit("open", { name: tab().name })}
        >${() => tab().name}<${Show} when=${() => tab().waiting}><span class="dot" title="millwright is waiting for you"></span><//></button>`}<//>
    </nav>
    <div class="links">
      <${Show} when=${() => m().landing}><a href=${() => m().landing}>Landing page</a><//>
      <a class="out" target="_blank" rel="noopener" href=${() => m().dashboard.href}>${() => m().dashboard.text}</a>
      <${Show} when=${() => m().login}><span class="who">${() => m().login}</span><//>
      <form class="signout" method="post" action="/auth/signout"><button type="submit">Sign out</button></form>
    </div>`;
});
