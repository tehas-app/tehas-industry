//! The answers of the two models and the tally (spec, "Two models"). Pure:
//! no network, clock or files, so every rule here has its own test.
//!
//! The scoring model answers with a label of the rubric and one to three
//! pieces of evidence, each naming a part of the cycle's record:
//!
//! ```json
//! {"label": "proportionate",
//!  "evidence": [{"pointer": "pr.body", "sentence": "The body says what changed in two lines."}]}
//! ```
//!
//! The checking model answers, in the order the pieces were given, whether
//! each is supported by the part it names:
//!
//! ```json
//! {"verdicts": ["supported", "not supported"]}
//! ```
//!
//! Code maps the label to its score with the rubric, decides `checked` or
//! `disputed`, and writes the reason. The model writes no free text longer
//! than one sentence per piece.

use rubrics::Rubric;
use serde::Deserialize;
use serde_json::{Value, json};

/// The most pieces of evidence a score may give.
pub const EVIDENCE_MAX: usize = 3;
/// The longest pointer or sentence of a piece, in characters. Long free text
/// is not asked for: the serving stack lost the start of long answers.
pub const TEXT_MAX: usize = 300;
/// The verdict words of the check.
pub const SUPPORTED: &str = "supported";
pub const NOT_SUPPORTED: &str = "not supported";
/// The reason of a score the scoring model gave no parseable label for.
pub const NO_LABEL: &str = "no label";
/// The reason of a score the checking model gave no parseable verdicts for.
pub const NO_CHECK: &str = "no check";

/// One piece of evidence: a part of the cycle's record and a sentence on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub pointer: String,
    pub sentence: String,
}

/// The scoring model's answer, parsed and checked against the rubric and
/// the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreAnswer {
    pub label: String,
    pub evidence: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScoreWire {
    label: String,
    evidence: Vec<EvidenceWire>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceWire {
    pointer: String,
    sentence: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckWire {
    verdicts: Vec<String>,
}

/// The JSON object in a model's text: the model may wrap it in a fence or a
/// sentence.
fn object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then(|| &text[start..=end])
}

/// Whitespace runs as one space, trimmed: a piece is one line.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(what: &str, text: &str) -> Result<String, String> {
    let text = one_line(text);
    if text.is_empty() {
        return Err(format!("a {what} is empty"));
    }
    if text.chars().count() > TEXT_MAX {
        return Err(format!("a {what} is longer than {TEXT_MAX} characters"));
    }
    Ok(text)
}

/// Parses the scoring model's text. The label must be one of the rubric's,
/// each pointer one of the record's parts (`parts`), and there must be one
/// to three pieces. Anything else does not parse, and says why.
pub fn parse_score(text: &str, rubric: &Rubric, parts: &[&str]) -> Result<ScoreAnswer, String> {
    let obj = object(text).ok_or("the answer holds no JSON object")?;
    let wire: ScoreWire = serde_json::from_str(obj)
        .map_err(|e| format!("the answer is not the score's form: {e}"))?;
    let label = wire.label.trim().to_owned();
    if rubric.score(&label).is_none() {
        return Err(format!(
            "{label:?} is not a label of rubric {:?}",
            rubric.name
        ));
    }
    if wire.evidence.is_empty() {
        return Err("the answer gives no evidence".to_owned());
    }
    if wire.evidence.len() > EVIDENCE_MAX {
        return Err(format!(
            "the answer gives {} pieces of evidence, more than {EVIDENCE_MAX}",
            wire.evidence.len()
        ));
    }
    let mut evidence = Vec::new();
    for e in wire.evidence {
        let pointer = short("pointer", &e.pointer)?;
        if !parts.contains(&pointer.as_str()) {
            return Err(format!("{pointer:?} is not a part of the record"));
        }
        evidence.push(Evidence {
            pointer,
            sentence: short("sentence", &e.sentence)?,
        });
    }
    Ok(ScoreAnswer { label, evidence })
}

/// Parses the checking model's text: one verdict per piece, in order, each
/// `supported` or `not supported`.
pub fn parse_check(text: &str, pieces: usize) -> Result<Vec<bool>, String> {
    let obj = object(text).ok_or("the answer holds no JSON object")?;
    let wire: CheckWire = serde_json::from_str(obj)
        .map_err(|e| format!("the answer is not the check's form: {e}"))?;
    if wire.verdicts.len() != pieces {
        return Err(format!(
            "the answer gives {} verdicts for {pieces} pieces of evidence",
            wire.verdicts.len()
        ));
    }
    wire.verdicts
        .iter()
        .map(|v| match one_line(v).to_lowercase().as_str() {
            SUPPORTED => Ok(true),
            NOT_SUPPORTED => Ok(false),
            other => Err(format!("{other:?} is not a verdict")),
        })
        .collect()
}

/// Whether a score holds after the check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// At least half the evidence is supported.
    Checked,
    /// Less than half is: kept and shown, left out of the pass rate.
    Disputed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Checked => "checked",
            State::Disputed => "disputed",
        }
    }
}

/// A piece of evidence with what the check said of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub pointer: String,
    pub sentence: String,
    pub supported: bool,
}

/// One cycle's result against one rubric.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Scored {
        label: String,
        score: f64,
        passed: bool,
        state: State,
        reason: String,
        evidence: Vec<Checked>,
    },
    /// No score will come for this rubric, for `reason`.
    Unscored { reason: String },
}

impl Outcome {
    /// The evidence as the store keeps it.
    pub fn evidence_json(&self) -> Value {
        match self {
            Outcome::Scored { evidence, .. } => Value::Array(
                evidence
                    .iter()
                    .map(|e| {
                        json!({
                            "pointer": e.pointer,
                            "sentence": e.sentence,
                            "supported": e.supported,
                        })
                    })
                    .collect(),
            ),
            Outcome::Unscored { .. } => json!([]),
        }
    }
}

/// The sentence with a full stop, for joining into the reason.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

/// The tally: the label's score from the rubric, `checked` when at least
/// half the evidence is supported, else `disputed`, and the reason in one
/// to three sentences from the label and the supported evidence.
/// `verdicts` holds one entry per piece of `answer`, as [`parse_check`]
/// gives them.
pub fn tally(rubric: &Rubric, answer: &ScoreAnswer, verdicts: &[bool]) -> Outcome {
    let Some(score) = rubric.score(&answer.label) else {
        return Outcome::Unscored {
            reason: NO_LABEL.to_owned(),
        };
    };
    if verdicts.len() != answer.evidence.len() || answer.evidence.is_empty() {
        return Outcome::Unscored {
            reason: NO_CHECK.to_owned(),
        };
    }
    let evidence: Vec<Checked> = answer
        .evidence
        .iter()
        .zip(verdicts)
        .map(|(e, &supported)| Checked {
            pointer: e.pointer.clone(),
            sentence: e.sentence.clone(),
            supported,
        })
        .collect();
    let held = evidence.iter().filter(|e| e.supported).count();
    let state = if held * 2 >= evidence.len() {
        State::Checked
    } else {
        State::Disputed
    };
    let mut reason = match state {
        State::Checked => format!("{}: {}.", rubric.name, answer.label),
        State::Disputed => format!(
            "{}: {}, disputed: {held} of {} pieces of evidence held up.",
            rubric.name,
            answer.label,
            evidence.len()
        ),
    };
    for e in evidence.iter().filter(|e| e.supported).take(2) {
        reason.push(' ');
        reason.push_str(&sentence(&format!(
            "{} ({})",
            e.sentence.trim_end_matches('.'),
            e.pointer
        )));
    }
    Outcome::Scored {
        label: answer.label.clone(),
        score,
        passed: rubric.passes(score),
        state,
        reason,
        evidence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rubric() -> Rubric {
        rubrics::parse(
            "---
name: Verbosity
description: \"Whether the output was proportionate.\"
pass: 1
labels:
  - value: \"proportionate\"
    description: \"Matched the work.\"
    score: 1
  - value: \"verbose\"
    description: \"Padded.\"
    score: 0.2
---
**Rubric**

Assess the output.

**Reason**

Quote one passage.
",
        )
        .unwrap()
    }

    const PARTS: &[&str] = &["pr.body", "step.3", "log.12"];

    fn answer(n: usize) -> ScoreAnswer {
        ScoreAnswer {
            label: "verbose".to_owned(),
            evidence: (0..n)
                .map(|i| Evidence {
                    pointer: PARTS[i].to_owned(),
                    sentence: format!("Piece {i} says so."),
                })
                .collect(),
        }
    }

    #[test]
    fn a_score_in_a_fence_parses() {
        let text = "Here it is:\n```json\n{\"label\": \"verbose\", \"evidence\": [{\"pointer\": \"pr.body\", \"sentence\": \"The body restates   the issue.\\n\"}]}\n```";
        let a = parse_score(text, &rubric(), PARTS).unwrap();
        assert_eq!(a.label, "verbose");
        assert_eq!(
            a.evidence,
            vec![Evidence {
                pointer: "pr.body".to_owned(),
                sentence: "The body restates the issue.".to_owned()
            }]
        );
    }

    #[test]
    fn a_score_that_breaks_a_rule_does_not_parse() {
        let r = rubric();
        let piece = r#"{"pointer": "pr.body", "sentence": "s"}"#;
        let cases = [
            ("no JSON at all".to_owned(), "no JSON object"),
            (r#"{"label": "verbose"}"#.to_owned(), "score's form"),
            (
                format!(r#"{{"label": "terse", "evidence": [{piece}]}}"#),
                "not a label",
            ),
            (
                r#"{"label": "verbose", "evidence": []}"#.to_owned(),
                "no evidence",
            ),
            (
                format!(r#"{{"label": "verbose", "evidence": [{piece},{piece},{piece},{piece}]}}"#),
                "more than 3",
            ),
            (
                r#"{"label": "verbose", "evidence": [{"pointer": "log.99", "sentence": "s"}]}"#
                    .to_owned(),
                "not a part of the record",
            ),
            (
                r#"{"label": "verbose", "evidence": [{"pointer": "pr.body", "sentence": "  "}]}"#
                    .to_owned(),
                "sentence is empty",
            ),
            (
                format!(
                    r#"{{"label": "verbose", "evidence": [{{"pointer": "pr.body", "sentence": "{}"}}]}}"#,
                    "x".repeat(TEXT_MAX + 1)
                ),
                "longer than",
            ),
            (
                format!(r#"{{"label": "verbose", "evidence": [{piece}], "why": "long text"}}"#),
                "unknown field",
            ),
        ];
        for (text, want) in cases {
            let err = parse_score(&text, &r, PARTS).unwrap_err();
            assert!(err.contains(want), "{text}: {err}");
        }
    }

    #[test]
    fn a_check_parses_in_order() {
        let v = parse_check(
            r#"{"verdicts": ["supported", "Not supported", " supported "]}"#,
            3,
        )
        .unwrap();
        assert_eq!(v, vec![true, false, true]);
    }

    #[test]
    fn a_check_that_breaks_a_rule_does_not_parse() {
        for (text, want) in [
            (r#"{"verdicts": ["supported"]}"#, "1 verdicts for 2"),
            (r#"{"verdicts": ["supported", "maybe"]}"#, "not a verdict"),
            (
                r#"{"verdicts": ["supported", "supported"], "why": "x"}"#,
                "unknown field",
            ),
            ("supported, supported", "no JSON object"),
        ] {
            let err = parse_check(text, 2).unwrap_err();
            assert!(err.contains(want), "{text}: {err}");
        }
    }

    #[test]
    fn half_the_evidence_supported_is_checked() {
        for (verdicts, want) in [
            (vec![true], State::Checked),
            (vec![false], State::Disputed),
            (vec![true, false], State::Checked),
            (vec![false, false], State::Disputed),
            (vec![true, false, false], State::Disputed),
            (vec![true, true, false], State::Checked),
        ] {
            let Outcome::Scored { state, .. } =
                tally(&rubric(), &answer(verdicts.len()), &verdicts)
            else {
                panic!("unscored");
            };
            assert_eq!(state, want, "{verdicts:?}");
        }
    }

    #[test]
    fn the_score_and_the_pass_come_from_the_rubric() {
        let mut a = answer(1);
        let Outcome::Scored { score, passed, .. } = tally(&rubric(), &a, &[true]) else {
            panic!("unscored");
        };
        assert_eq!((score, passed), (0.2, false));
        a.label = "proportionate".to_owned();
        let Outcome::Scored { score, passed, .. } = tally(&rubric(), &a, &[true]) else {
            panic!("unscored");
        };
        assert_eq!((score, passed), (1.0, true));
    }

    #[test]
    fn the_reason_names_the_label_and_at_most_two_supported_pieces() {
        let Outcome::Scored { reason, .. } = tally(&rubric(), &answer(3), &[true, true, true])
        else {
            panic!("unscored");
        };
        assert_eq!(
            reason,
            "Verbosity: verbose. Piece 0 says so (pr.body). Piece 1 says so (step.3)."
        );
        let Outcome::Scored {
            reason, evidence, ..
        } = tally(&rubric(), &answer(3), &[false, true, false])
        else {
            panic!("unscored");
        };
        assert_eq!(
            reason,
            "Verbosity: verbose, disputed: 1 of 3 pieces of evidence held up. Piece 1 says so (step.3)."
        );
        assert_eq!(
            evidence.iter().map(|e| e.supported).collect::<Vec<_>>(),
            vec![false, true, false]
        );
    }

    #[test]
    fn a_tally_without_its_verdicts_is_unscored() {
        assert_eq!(
            tally(&rubric(), &answer(2), &[true]),
            Outcome::Unscored {
                reason: NO_CHECK.to_owned()
            }
        );
        let mut a = answer(1);
        a.label = "missing".to_owned();
        assert_eq!(
            tally(&rubric(), &a, &[true]),
            Outcome::Unscored {
                reason: NO_LABEL.to_owned()
            }
        );
    }

    #[test]
    fn the_evidence_is_kept_with_its_verdicts() {
        let o = tally(&rubric(), &answer(2), &[true, false]);
        assert_eq!(
            o.evidence_json(),
            json!([
                {"pointer": "pr.body", "sentence": "Piece 0 says so.", "supported": true},
                {"pointer": "step.3", "sentence": "Piece 1 says so.", "supported": false},
            ])
        );
    }
}
