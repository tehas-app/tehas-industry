// The reading of what a report says waits, checked here as it is checked in
// Rust (tests/it/ask_report.rs). The page and the library read the same shape,
// so a line that is a row on one side is a row on the other, and a line that
// is not is refused by both. Run with: node crates/workshop/tests/ask_page.js
"use strict";

const path = require("path");
// The reader lives in the conversation's model, which is pure; Node loads
// the module with `require` as the page's browser loads it with `import`.
const Chat = require(path.join(__dirname, "..", "assets", "industry-chat-talk.model.js"));

const C = "choices:";
const waits = (issue, question, opts) =>
  `- #${issue} https://github.com/o/r/pull/${issue} ${question} ${C} ${opts.join(" | ")}`;

let failed = 0;
function eq(what, got, want) {
  const a = JSON.stringify(got);
  const b = JSON.stringify(want);
  if (a !== b) {
    failed += 1;
    console.log(`FAIL ${what}\n  got  ${a}\n  want ${b}`);
  }
}

// A line the skill teaches reads as a row.
eq("a waits-line reads", Chat.parseWaits(waits(1260, "Read and merge, or restart?", ["Read and merge (my pick)", "Restart with raised build memory", "Leave it"])), {
  issue: 1260,
  question: "Read and merge, or restart?",
  options: ["Read and merge (my pick)", "Restart with raised build memory", "Leave it"],
  link: "o/r/pull/1260",
});

// A line that is not one is refused, not guessed at.
for (const no of [
  "",
  "nothing new",
  "nothing waits",
  "#1260 https://github.com/o/r/pull/1260 q choices: Yes", // no bullet
  "- 1260 https://github.com/o/r/pull/1260 q choices: Yes", // the id is bare
  "- #0 https://github.com/o/r/pull/0 q choices: Yes", // no issue 0
  "- #1260 github.com/o/r/pull/1260 q choices: Yes", // no scheme
  "- #1260 http://github.com/o/r/pull/1260 q choices: Yes", // not https
  "- #1260 https://example.org/o/r/pull/1260 q choices: Yes", // not GitHub
  "- #1260 https://github.com/o/r/pull/1260/commits q choices: Yes", // not a plain page
  "- #1260 https://github.com/o/r/pull/1260?q choices: Yes", // no query
  "- #1260 https://github.com/o/r/pull/1260 q choices", // the marker without its colon
  "- #7 https://github.com/o/r/pull/7 <b>q</b> choices: Yes", // markup in the question
  "- #1260 https://github.com/o/r/pull/1260 " + "q".repeat(161) + " choices: Yes", // too long
]) {
  eq(`refused: ${no}`, Chat.parseWaits(no), null);
}

// A choice holding markup is no list of choices, so the row keeps its
// question and loses its buttons; the typed box answers it. That something
// waits is what must never be hidden.
const markup = Chat.parseWaits("- #7 https://github.com/o/r/pull/7 q choices: <b>Yes</b>");
eq("markup in a choice costs the buttons", markup && [markup.question, markup.options], ["q", []]);

// A page that is not the ask's own is refused, so a row never opens another
// issue's page.
eq("another issue's page", Chat.parseWaits("- #1260 https://github.com/o/r/pull/1 q choices: Yes"), null);

// An ask may wait with no choices, or with a list too long for a button. Both
// still say the wait exists, and the typed box answers them.
const none = Chat.parseWaits("- #7 https://github.com/o/r/issues/7 Which raise? choices:");
eq("no choices keeps the row", none && [none.issue, none.question, none.options], [7, "Which raise?", []]);
const many = Chat.parseWaits(waits(7, "Which?", ["a", "b", "c", "d", "e"]));
eq("too many choices gives no buttons", many && many.options, []);
eq("four choices is still a decision", Chat.parseWaits(waits(7, "Which?", ["a", "b", "c", "d"])).options, ["a", "b", "c", "d"]);

// The report as a whole: rows in the order written, a wait named twice once,
// and prose that is not a row.
const report = [
  "2 pushes, 1 merged.",
  "",
  Chat.WAITS_HEAD,
  "",
  waits(1260, "Read and merge, or restart?", ["Read and merge", "Restart"]),
  waits(1207, "Name the findings backlog.", []),
  waits(1260, "A second line for the same issue.", ["Yes"]),
  "",
  "Nothing else waits.",
].join("\n");
eq(
  "the report's waits",
  Chat.waitsOf(report).map((r) => [r.issue, r.question]),
  [
    [1260, "Read and merge, or restart?"],
    [1207, "Name the findings backlog."],
  ],
);
eq("a heading with its row on one line", Chat.waitsOf(Chat.WAITS_HEAD + " " + waits(9, "Grant the path?", ["Yes"])).map((r) => r.issue), [9]);
eq("prose after the heading", Chat.waitsOf(Chat.WAITS_HEAD + "\nprose, not a row"), []);
eq("a report that says nothing", Chat.waitsOf("NOTHING_NEW"), []);

// What a button sends, which is what the millwright reads back and answers.
eq("a button's message", Chat.answerText(1260, "Read and merge"), "For #1260: Read and merge");

if (failed) {
  console.log(`${failed} failed`);
  process.exit(1);
}
console.log("ok  the page reads what a report says waits");
