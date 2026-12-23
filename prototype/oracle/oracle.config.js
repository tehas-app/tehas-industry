// The oracle's settings for the industry's prototype and its built pages.
// Paths are relative to this file. The built run asks the fixture mode of
// #2095: `cargo xtask oracle-fixture` serves the workshop's own router in
// process, seeded with the sample world, on a free port.

export default {
  // The prototype, served without a build, and the scenarios run on it.
  prototype: "../index.html",
  scenarios: "./scenarios.js",
  // How the prototype's address names a sample world (`p.goto(route, name)`).
  sample: (name) => "?sample=" + encodeURIComponent(name),
  // jsdom has no confirm(); the milestones' presses ask one. Yes, here.
  standIns: (w) => {
    w.confirm = () => true;
  },
  built: {
    // The fixture serves the pages under this base; it also answers the
    // pages' own absolute paths, which the links in the markup carry.
    base: "/w",
    fixture: {
      command: "cargo",
      args: ["run", "--quiet", "-p", "xtask", "--", "oracle-fixture", "{scratch}"],
      // The first group is the address the fixture serves at. The kit reads
      // the line as it arrives, in pieces, so the pattern waits for its end:
      // a piece may stop before the port.
      ready: /oracle-fixture: listening on (http:\/\/\S+)\r?\n/,
    },
    page: {
      module: "./built-page.js",
      export: "start",
      // The module's export is the boot itself: the kit's page is what it
      // returns, with its `stop` for when the driver closes the page.
      start: (P, o) => P(o),
    },
    // A fresh world before each page: the sample the scenario asked for,
    // or the default world.
    reset: {
      path: "/__oracle/reset",
      body: (sample) => JSON.stringify(sample ? { sample } : {}),
    },
    // The chat's and the ticket's event streams stay open for good, so the
    // waits do not count them as calls still out; neither does the
    // landing's live file, which no page here opens.
    // The events address carries its query (`?viewer=…`), so the path is
    // what names it, with the accept header as the other half of the sign.
    live: (url, accept) =>
      String(accept || "").toLowerCase().includes("text/event-stream") ||
      new URL(url).pathname.endsWith("/events"),
  },
};
