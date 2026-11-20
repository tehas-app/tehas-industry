// The chat bar's model: the tabs and the links beside them. Pure: no DOM
// and no library.

/**
 * @param {{ name: string, waiting?: boolean }[]} factories
 * @param {string | null} current
 * @param {string | undefined} domain chat.<domain>: the other sites are under it
 * @param {string | undefined} login who is signed in
 */
export function barView(factories, current, domain, login) {
  return {
    tabs: factories.map((f) => ({ name: f.name, on: f.name === current, waiting: Boolean(f.waiting) })),
    landing: domain ? "//industry." + domain + "/" : null,
    dashboard:
      domain && current ? { href: "//" + current + "." + domain + "/", text: current + " dashboard ↗" } : { href: null, text: "" },
    login: login || null,
  };
}
