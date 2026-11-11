// Puts markup the server rendered in place: Markdown from the workshop's
// one renderer (src/markdown.rs), whose every run of text is escaped
// there. Never text from GitHub, a model or a person as it came: that is
// set as text. The chat page and the ticket page load it; the concierge and
// the wizard do not, so their pages keep no way to make HTML.
"use strict";

const Swap = (() => {
  // `markup` as nodes, ready to append.
  function nodes(markup) {
    const t = document.createElement("template");
    t.innerHTML = typeof markup === "string" ? markup : "";
    return t.content;
  }

  return { nodes };
})();
