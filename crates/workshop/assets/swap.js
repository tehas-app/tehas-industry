// Puts markup the server rendered in place: Markdown from the workshop's
// one renderer (`site::markdown`, crates/site/src/markdown.rs), and the
// ticket page's parts (src/ticket_parts.rs), whose every run of text is
// escaped there. Never text from GitHub, a model or a person as it came:
// that is set as text.
// The chat page and the ticket page load it; the concierge and the wizard
// do not, so their pages keep no way to make HTML.

export const Swap = (() => {
  // `markup` as nodes, ready to append.
  function nodes(markup) {
    const t = document.createElement("template");
    t.innerHTML = typeof markup === "string" ? markup : "";
    return t.content;
  }

  // Puts `markup`, one part the server rendered, in place of the element of
  // `root` marked `data-part` with its `name`, and answers the new element,
  // or null when nothing changed. The markup must be that one part, marked
  // the same. A part marked `data-partial`, from a first view built from
  // what the server held, never replaces one that is not.
  function part(root, name, markup) {
    const old = root.querySelector('[data-part="' + name + '"]');
    const fresh = /** @type {HTMLElement | null} */ (nodes(markup).firstElementChild);
    if (!old || !fresh || fresh.dataset.part !== name) return null;
    if (fresh.hasAttribute("data-partial") && !old.hasAttribute("data-partial")) return null;
    old.replaceWith(fresh);
    return fresh;
  }

  return { nodes, part };
})();
