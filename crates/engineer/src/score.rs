//! Scoring one cycle (spec, "Two models"): the scoring model labels the
//! cycle against each rubric, the checking model checks each piece of
//! evidence, and [`tally`] keeps the result. The models are [`Prompt`]s, so
//! the tests use fakes.
//!
//! An answer that does not parse is asked for once more; a second failure
//! records the rubric as `unscored: no label` (or `no check`, when it is the
//! checking model's). A model that does not answer at all leaves the cycle
//! queued with nothing written: a score is never written with one model.

use std::time::Duration;

use model_client::{Gateway, Prompt};
use rubrics::Rubric;
use serde_json::{Value, json};

use crate::store::{NewScore, Store};
use crate::tally::{
    self, EVIDENCE_MAX, NO_CHECK, NO_LABEL, NOT_SUPPORTED, Outcome, SUPPORTED, ScoreAnswer,
    TEXT_MAX,
};

/// The bound of one question. The replay measured about 9 s per run.
pub const TIMEOUT: Duration = Duration::from_secs(300);

/// A model through industry's gateway at `url`, pool `pool`, under the
/// engineer's own key, `INDUSTRY_ENGINEER_GATEWAY_KEY` (spec, "Settings"), so
/// its calls are counted with the rest of the model traffic.
pub fn gateway(url: &str, pool: &str, key: String, model: &str) -> Gateway {
    Gateway::new(url, pool, key, model).timeout(TIMEOUT)
}

/// One part of a cycle's record: what a piece of evidence may point at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// A short name, such as `pr.body`, `step.3` or `log.120`.
    pub id: String,
    pub text: String,
}

/// What the models read of one cycle: its parts, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub parts: Vec<Part>,
}

impl Record {
    fn ids(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.id.as_str()).collect()
    }

    fn part(&self, id: &str) -> &str {
        self.parts
            .iter()
            .find(|p| p.id == id)
            .map_or("", |p| p.text.as_str())
    }
}

fn labels(rubric: &Rubric) -> String {
    rubric
        .labels
        .iter()
        .map(|l| format!("- `{}`: {}", l.value, l.description))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the scoring model is asked.
pub fn score_prompt(rubric: &Rubric, record: &Record) -> String {
    let parts = record
        .parts
        .iter()
        .map(|p| format!("[{}]\n{}", p.id, p.text.trim_end()))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "You score one merged cycle of a software factory against one rubric.\n\n\
         # Rubric: {name}\n\n{description}\n\nLabels:\n{labels}\n\n{body}\n\n\
         # The cycle's record\n\nEach part starts with its pointer in brackets.\n\n{parts}\n\n\
         # Answer\n\nAnswer with one JSON object and nothing else: \
         {{\"label\": one of the labels, \"evidence\": one to {EVIDENCE_MAX} pieces, each \
         {{\"pointer\": the pointer of a part above, \"sentence\": one sentence of at most \
         {TEXT_MAX} characters on what that part shows}}}}.",
        name = rubric.name,
        description = rubric.description,
        labels = labels(rubric),
        body = rubric.body,
    )
}

/// The schema the scoring model's answer is held to.
pub fn score_schema(rubric: &Rubric, record: &Record) -> Value {
    let labels: Vec<&str> = rubric.labels.iter().map(|l| l.value.as_str()).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["label", "evidence"],
        "properties": {
            "label": {"type": "string", "enum": labels},
            "evidence": {
                "type": "array",
                "minItems": 1,
                "maxItems": EVIDENCE_MAX,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["pointer", "sentence"],
                    "properties": {
                        "pointer": {"type": "string", "enum": record.ids()},
                        "sentence": {"type": "string", "maxLength": TEXT_MAX},
                    },
                },
            },
        },
    })
}

/// What the checking model is asked: the rubric, the label and each piece
/// with the part it points at. Nothing else of the scoring model's answer.
pub fn check_prompt(rubric: &Rubric, answer: &ScoreAnswer, record: &Record) -> String {
    let meaning = rubric
        .labels
        .iter()
        .find(|l| l.value == answer.label)
        .map_or("", |l| l.description.as_str());
    let pieces = answer
        .evidence
        .iter()
        .enumerate()
        .map(|(i, e)| {
            format!(
                "## Piece {n}\n\nClaim: {sentence}\n\nThe part it points at, [{pointer}]:\n{part}",
                n = i + 1,
                sentence = e.sentence,
                pointer = e.pointer,
                part = record.part(&e.pointer).trim_end(),
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "You check the evidence for a label given to a cycle of a software factory.\n\n\
         # Rubric: {name}\n\n{description}\n\n\
         # The label: `{label}`\n\n{meaning}\n\n\
         # The evidence\n\n{pieces}\n\n\
         # Answer\n\nFor each piece, in order, say whether the part it points at supports the \
         claim and the label. Be strict: a claim the part does not show is not supported. \
         Answer with one JSON object and nothing else: \
         {{\"verdicts\": [\"{SUPPORTED}\" or \"{NOT_SUPPORTED}\", one per piece]}}.",
        name = rubric.name,
        description = rubric.description,
        label = answer.label,
    )
}

/// The schema the checking model's answer is held to.
pub fn check_schema(pieces: usize) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdicts"],
        "properties": {
            "verdicts": {
                "type": "array",
                "minItems": pieces,
                "maxItems": pieces,
                "items": {"type": "string", "enum": [SUPPORTED, NOT_SUPPORTED]},
            },
        },
    })
}

/// The question once more, after an answer that did not parse.
fn again(ask: &str, why: &str) -> String {
    format!("{ask}\n\nYour last answer could not be read: {why}. Answer with the JSON object only.")
}

/// One rubric's result, and the tokens it cost whatever came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    pub tokens: u64,
    /// An error is a model that did not answer.
    pub outcome: Result<Outcome, String>,
}

/// Asks `model` until `parse` takes its answer, at most twice. `Ok(None)`
/// when neither answer parsed.
pub(crate) async fn ask_twice<T>(
    model: &impl Prompt,
    ask: &str,
    schema: &Value,
    tokens: &mut u64,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let first = model.ask(ask, Some(schema)).await?;
    *tokens += first.tokens;
    let why = match parse(&first.text) {
        Ok(t) => return Ok(Some(t)),
        Err(why) => why,
    };
    let second = model.ask(&again(ask, &why), Some(schema)).await?;
    *tokens += second.tokens;
    Ok(parse(&second.text).ok())
}

/// Scores one cycle against one rubric with both models.
pub async fn score_rubric(
    scorer: &impl Prompt,
    checker: &impl Prompt,
    rubric: &Rubric,
    record: &Record,
) -> Attempt {
    let mut tokens = 0;
    let outcome = async {
        let ids = record.ids();
        let Some(answer) = ask_twice(
            scorer,
            &score_prompt(rubric, record),
            &score_schema(rubric, record),
            &mut tokens,
            |text| tally::parse_score(text, rubric, &ids),
        )
        .await?
        else {
            return Ok(Outcome::Unscored {
                reason: NO_LABEL.to_owned(),
            });
        };
        let pieces = answer.evidence.len();
        let Some(verdicts) = ask_twice(
            checker,
            &check_prompt(rubric, &answer, record),
            &check_schema(pieces),
            &mut tokens,
            |text| tally::parse_check(text, pieces),
        )
        .await?
        else {
            return Ok(Outcome::Unscored {
                reason: NO_CHECK.to_owned(),
            });
        };
        Ok(tally::tally(rubric, &answer, &verdicts))
    }
    .await;
    Attempt { tokens, outcome }
}

/// What is kept with each score of a cycle beside the result (spec,
/// "Output").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keep {
    /// The commit the rubrics were read at.
    pub rubric_commit: String,
    /// What was in place when the cycle ran: the factory's tehas tag, the
    /// industry release, the skills and settings commits, `MW_TRAITS`.
    pub context: Value,
    /// The cycle's run time and tokens, when known.
    pub run_seconds: Option<u64>,
    pub tokens: Option<u64>,
}

/// The UTC day of a time, as the store counts spend.
pub fn day(now: i64) -> i64 {
    now.div_euclid(86_400)
}

/// Scores a queued cycle against every rubric that applies and writes the
/// scores in one go, the cycle then `scored`. The tokens spent are counted
/// for the day either way. A model that does not answer writes no score and
/// leaves the cycle queued, and the error says which.
#[allow(clippy::too_many_arguments)]
pub async fn score_cycle(
    store: &mut Store,
    scorer: &impl Prompt,
    checker: &impl Prompt,
    factory: &str,
    pr: u64,
    rubrics: &[&Rubric],
    record: &Record,
    keep: &Keep,
    now: i64,
) -> Result<usize, String> {
    if scorer.name() == checker.name() {
        return Err(format!(
            "{} would check its own scores; the two models must differ",
            scorer.name()
        ));
    }
    let mut spent = 0;
    let mut outcomes = Vec::new();
    for rubric in rubrics {
        let a = score_rubric(scorer, checker, rubric, record).await;
        spent += a.tokens;
        match a.outcome {
            Ok(o) => outcomes.push((rubric.name.clone(), o)),
            Err(e) => {
                store.spend(day(now), spent)?;
                return Err(format!("{factory} #{pr}, rubric {:?}: {e}", rubric.name));
            }
        }
    }
    store.spend(day(now), spent)?;
    let rows: Vec<NewScore> = outcomes
        .iter()
        .map(|(rubric, outcome)| NewScore {
            rubric,
            rubric_commit: &keep.rubric_commit,
            outcome,
            score_model: scorer.name(),
            check_model: checker.name(),
            context: &keep.context,
            run_seconds: keep.run_seconds,
            tokens: keep.tokens,
        })
        .collect();
    store.record_scores(factory, pr, &rows, now)?;
    Ok(rows.len())
}
