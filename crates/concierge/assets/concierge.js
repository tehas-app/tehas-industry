// The concierge's page. What it shows comes from a model, an issue or a
// stranger, so all of it is drawn as text, and the one link it makes it
// builds itself (industry-concierge.render.js). The secret goes in a header
// and in storage, never a URL.

import { start, view } from "./industry-concierge.render.js";

export { view };
export const Concierge = { start };

if (typeof document !== "undefined" && document.body.dataset.project) {
  const { project, repo, open } = document.body.dataset;
  Concierge.start({
    root: document.body,
    project,
    repo,
    open: open === "true",
    storage: () => window.localStorage,
    clipboard: navigator.clipboard,
    later: (fn, ms) => window.setTimeout(fn, ms),
    select: (node) => window.getSelection().selectAllChildren(node),
    copySelected: () => {
      try {
        return document.execCommand("copy");
      } catch {
        return false;
      }
    },
  });
}
