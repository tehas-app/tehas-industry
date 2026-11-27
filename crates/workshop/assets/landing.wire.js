// The landing page's one client. The page opens its live stream itself
// (landing.js): the blocks that move each second are drawn by the server
// and arrive as JSON, and that one reading parses here, at the edge, as
// the ticket's press and the wizard's answer do in their wire modules.

// What the stream's `second` event carries: the two blocks the server
// drew, the line of requests in flight and the graph's body. The page
// reads only these, and only as text, as it always did.
/**
 * @typedef {{ flight?: string, html?: string }} SecondData
 */

// A `second` event's data as the page reads it, or null when the text is
// not JSON: a second that does not read draws nothing, as the page did
// when the parse threw.
/** @param {string} text @returns {{ data: SecondData } | null} */
export function secondData(text) {
  try {
    return { data: JSON.parse(text) };
  } catch (_) {
    return null;
  }
}
