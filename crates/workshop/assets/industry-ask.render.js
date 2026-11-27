// One read of an address through the kit's feed (kit/feed.js), for a page
// that reads when something happens rather than on a period: the wizard's.
// A feed asks as soon as it is made, so a read makes
// one and waits for that first answer; a second read of the same address
// and options while one is out asks once more after it, as the feed's
// refresh does, so two reads never cross. Reads keyed as the kit keys its
// feeds, so other options are another read. The feed goes when no read of
// it is left.
// No drawing: a render module with no element.
import { createEffect, createRoot, runWithOwner, untrack } from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { feed } from "../../../vendor/tehas/host/fun/kit/feed.js";
import { keyOf } from "../../../vendor/tehas/host/fun/kit/request.js";
/** @import { FeedOptions } from "../../../vendor/tehas/host/fun/kit/feed.js" */
/** @import { Owner } from "../../../vendor/tehas/host/fun/kit/vendor/solid.js" */

// The options kit/feed.js keys a feed by.
const KEYED = ["headers", "credentials", "parse", "accept", "expose"];

/**
 * The reads of one page under `owner`, whose disposal ends them. `ask(src,
 * options)` gives the answer of one read: `{ ok: true, status, data }`, or
 * `{ ok: false, status: 0, error }` when no answer came.
 * @param {Owner | null} owner
 * @returns {(src: string, options: FeedOptions) => Promise<{ ok: boolean, status: number, data?: { [field: string]: unknown }, error?: unknown }>}
 */
export function asks(owner) {
  const out = new Map();
  return async (src, options) => {
    const key = keyOf("feed", src, options, KEYED);
    let read = out.get(key);
    let answer;
    if (read) {
      read.n += 1;
      answer = read.feed.refresh();
    } else {
      read = runWithOwner(owner, () =>
        createRoot((dispose) => {
          const f = feed(src, options);
          const first = new Promise((done) =>
            createEffect(() => f.data(), {
              effect: (data) => done({ ok: true, status: untrack(() => f.meta())?.status ?? 0, data }),
              error: (error) => done({ ok: false, status: 0, error }),
            }),
          );
          return { feed: f, first, dispose, n: 1 };
        }),
      );
      out.set(key, read);
      answer = read.first;
    }
    const a = await answer;
    read.n -= 1;
    if (read.n === 0) {
      out.delete(key);
      read.dispose();
    }
    return a;
  };
}
