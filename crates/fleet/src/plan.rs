//! The plan a person approves, and the one serialiser that turns it into
//! the bytes the ticket signs.
//!
//! The bytes are JSON with the keys in the order written here, never a
//! map's iteration order, so one plan value always gives one byte string.
//! A field the plan does not carry is written with its empty value, so an
//! absent field and an empty one give the same bytes and a caller cannot
//! make two byte strings of what it takes for one plan. A change here
//! changes the golden fixture in `tests/fixtures`, on purpose.

/// The version of the byte form, written first.
pub const FORMAT: u32 = 1;

/// One industry's rollout, in the order it runs: the host's programs, then
/// the factories.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The industry, a name `settings::is_name` takes.
    pub industry: String,
    /// The commit of the laptop's settings checkout the plan was made from.
    pub settings: Option<String>,
    /// The host's programs, when they move.
    pub release: Option<Move>,
    /// The factories that move, in the order they move.
    pub factories: Vec<Factory>,
}

/// A release tag moving from one value to another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// One factory's move.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// The canonical bytes of `plan`: what is written to the host and what the
/// ticket signs.
pub fn canonical(plan: &Plan) -> Vec<u8> {
    let none = Move::default();
    let release = plan.release.as_ref().unwrap_or(&none);
    let mut s = format!(
        "{{\"format\":{FORMAT},\"industry\":{},\"settings\":{},\"release\":{},\"factories\":[",
        text(&plan.industry),
        text(plan.settings.as_deref().unwrap_or("")),
        moved(&release.from, &release.to),
    );
    for (i, f) in plan.factories.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"name\":{},\"from\":{},\"to\":{}}}",
            text(&f.name),
            text(&f.from),
            text(&f.to)
        ));
    }
    s.push_str("]}");
    s.into_bytes()
}

fn moved(from: &str, to: &str) -> String {
    format!("{{\"from\":{},\"to\":{}}}", text(from), text(to))
}

fn text(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}
