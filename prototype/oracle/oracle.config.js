// The oracle's settings for the industry's prototype. Paths are relative to
// this file. There is no built run yet: the built pages' fixture mode comes
// with #2095, and its `built` section with it.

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
};
