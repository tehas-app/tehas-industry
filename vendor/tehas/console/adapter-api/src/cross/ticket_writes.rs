//! The crossings the `ticket-writes` resource reaches: the write's own
//! types, `to` and `from`, beside the ones `tickets` already crosses. What
//! the ports check when a value is made, `from` checks again.

/// The write's types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{
        close_reason, kind, mark, marker, marker_kind, outcome, priority, ticket_key,
    };
    use tehas_ports as p;

    pub fn applied_step_part(a: &p::Applied<p::StepPart>) -> w::AppliedStepPart {
        w::AppliedStepPart {
            done: a.done.iter().map(step_part).collect(),
            stopped: a
                .stopped
                .as_ref()
                .map(|(part, o)| (step_part(part), outcome(o))),
        }
    }

    pub fn body(v: &p::Body) -> w::Body {
        match v {
            p::Body::Text(t) => w::Body::Text(t.clone()),
            p::Body::Summed(s) => w::Body::Summed(sum(s)),
        }
    }

    pub fn mark_spec(v: &p::MarkSpec) -> w::MarkSpec {
        w::MarkSpec {
            name: v.name.as_str().to_string(),
            colour: v.colour.as_ref().map(|c| c.as_str().to_string()),
            about: v.about.clone(),
        }
    }

    pub fn marker_edit(v: &p::MarkerEdit) -> w::MarkerEdit {
        w::MarkerEdit {
            set: v.set.iter().map(marker).collect(),
            drop: v
                .drop
                .iter()
                .map(|(kind, key)| {
                    (
                        marker_kind(kind),
                        key.as_ref().map(|k| k.as_str().to_string()),
                    )
                })
                .collect(),
        }
    }

    pub fn new_ticket(v: &p::NewTicket) -> w::NewTicket {
        w::NewTicket {
            title: v.title.clone(),
            text: body(&v.text),
            markers: v.markers.iter().map(marker).collect(),
            marks: v.marks.iter().map(mark).collect(),
            kind: v.kind.as_ref().map(kind),
            priority: priority(&v.priority),
            target: v.target.as_ref().map(|t| t.as_str().to_string()),
            parent: v.parent.as_ref().map(ticket_key),
        }
    }

    pub fn posted_comment_id(v: &p::Posted<p::CommentId>) -> w::PostedCommentId {
        w::PostedCommentId {
            id: v.id.as_str().to_string(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn posted_ticket_key(v: &p::Posted<p::TicketKey>) -> w::PostedTicketKey {
        w::PostedTicketKey {
            id: ticket_key(&v.id),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn step(v: &p::Step) -> w::Step {
        w::Step {
            note: v.note.clone(),
            markers: v.markers.iter().map(marker).collect(),
            unmark: v.unmark.iter().map(mark).collect(),
            mark: v.mark.iter().map(mark).collect(),
            close: v.close.as_ref().map(close_reason),
        }
    }

    pub fn step_part(v: &p::StepPart) -> w::StepPart {
        match v {
            p::StepPart::Note => w::StepPart::Note,
            p::StepPart::Unmark(a) => w::StepPart::Unmark(mark(a)),
            p::StepPart::Mark(a) => w::StepPart::Mark(mark(a)),
            p::StepPart::Close => w::StepPart::Close,
        }
    }

    pub fn sum(v: &p::Sum) -> w::Sum {
        w::Sum {
            sha256: v.sha256.as_str().to_string(),
            len: v.len.to_string(),
        }
    }

    pub fn target_edit(v: &p::TargetEdit) -> w::TargetEdit {
        match v {
            p::TargetEdit::Retitle(t) => w::TargetEdit::Retitle(t.clone()),
            p::TargetEdit::Due(d) => w::TargetEdit::Due(d.map(|a| a.secs())),
            p::TargetEdit::Close => w::TargetEdit::Close,
            p::TargetEdit::Reopen => w::TargetEdit::Reopen,
        }
    }

    pub fn unprepared(v: &p::Unprepared) -> w::Unprepared {
        w::Unprepared {
            mark: v.mark.as_ref().map(|m| m.as_str().to_string()),
            why: outcome(&v.why),
        }
    }
}

/// The write's types read back, each checked against what the ports' own
/// constructors demand.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{
        close_reason, decimal, kind, list, mark, marker, marker_kind, outcome, priority,
        ticket_key, web_link, MALFORMED,
    };
    use tehas_ports as p;

    pub fn applied_step_part(v: w::AppliedStepPart) -> p::Got<p::Applied<p::StepPart>> {
        let mut out = p::Applied::default();
        out.done = list(v.done, step_part)?;
        out.stopped = v
            .stopped
            .map(|(part, o)| Ok((step_part(part)?, outcome(o))))
            .transpose()?;
        Ok(out)
    }

    pub fn body(v: w::Body) -> p::Got<p::Body> {
        Ok(match v {
            w::Body::Text(t) => p::Body::Text(t),
            w::Body::Summed(s) => p::Body::Summed(sum(s)?),
        })
    }

    pub fn mark_spec(v: w::MarkSpec) -> p::Got<p::MarkSpec> {
        Ok(p::MarkSpec {
            name: p::MarkName::new(v.name).map_err(|_| MALFORMED)?,
            colour: v
                .colour
                .map(p::Colour::new)
                .transpose()
                .map_err(|_| MALFORMED)?,
            about: v.about,
        })
    }

    pub fn marker_edit(v: w::MarkerEdit) -> p::Got<p::MarkerEdit> {
        Ok(p::MarkerEdit {
            set: list(v.set, marker)?,
            drop: list(v.drop, |(kind, key)| {
                Ok((
                    marker_kind(kind)?,
                    key.map(p::MarkerKey::new)
                        .transpose()
                        .map_err(|_| MALFORMED)?,
                ))
            })?,
        })
    }

    pub fn new_ticket(v: w::NewTicket) -> p::Got<p::NewTicket> {
        Ok(p::NewTicket {
            title: v.title,
            text: body(v.text)?,
            markers: list(v.markers, marker)?,
            marks: list(v.marks, mark)?,
            kind: v.kind.map(kind).transpose()?,
            priority: priority(v.priority)?,
            target: v.target.map(p::TargetId::new),
            parent: v.parent.map(ticket_key).transpose()?,
        })
    }

    pub fn posted_comment_id(v: w::PostedCommentId) -> p::Got<p::Posted<p::CommentId>> {
        Ok(p::Posted::new(p::CommentId::new(v.id), web_link(v.link)?))
    }

    pub fn posted_ticket_key(v: w::PostedTicketKey) -> p::Got<p::Posted<p::TicketKey>> {
        Ok(p::Posted::new(ticket_key(v.id)?, web_link(v.link)?))
    }

    pub fn step(v: w::Step) -> p::Got<p::Step> {
        Ok(p::Step {
            note: v.note,
            markers: list(v.markers, marker)?,
            unmark: list(v.unmark, mark)?,
            mark: list(v.mark, mark)?,
            close: v.close.map(close_reason).transpose()?,
        })
    }

    pub fn step_part(v: w::StepPart) -> p::Got<p::StepPart> {
        Ok(match v {
            w::StepPart::Note => p::StepPart::Note,
            w::StepPart::Unmark(a) => p::StepPart::Unmark(mark(a)?),
            w::StepPart::Mark(a) => p::StepPart::Mark(mark(a)?),
            w::StepPart::Close => p::StepPart::Close,
        })
    }

    pub fn sum(v: w::Sum) -> p::Got<p::Sum> {
        Ok(p::Sum {
            sha256: p::Sha256::new(v.sha256).map_err(|_| MALFORMED)?,
            len: decimal(&v.len)?,
        })
    }

    pub fn target_edit(v: w::TargetEdit) -> p::Got<p::TargetEdit> {
        Ok(match v {
            w::TargetEdit::Retitle(t) => p::TargetEdit::Retitle(t),
            w::TargetEdit::Due(d) => p::TargetEdit::Due(d.map(p::At::new)),
            w::TargetEdit::Close => p::TargetEdit::Close,
            w::TargetEdit::Reopen => p::TargetEdit::Reopen,
        })
    }

    pub fn unprepared(v: w::Unprepared) -> p::Got<p::Unprepared> {
        let mut out = p::Unprepared::new(outcome(v.why));
        out.mark = v
            .mark
            .map(p::MarkName::new)
            .transpose()
            .map_err(|_| MALFORMED)?;
        Ok(out)
    }
}

/// Each write type crosses to the world's and back as itself.
#[cfg(test)]
mod tests {
    use super::{from, to};
    use tehas_ports as p;

    #[test]
    fn the_write_types_cross_both_ways_as_themselves() {
        let name = || p::MarkName::new("area: docs").unwrap();
        let spec = p::MarkSpec {
            name: name(),
            colour: Some(p::Colour::new("0e8a16").unwrap()),
            about: Some("the docs area".into()),
        };
        assert_eq!(from::mark_spec(to::mark_spec(&spec)).unwrap(), spec);
        let spec = p::MarkSpec {
            name: name(),
            colour: None,
            about: None,
        };
        assert_eq!(from::mark_spec(to::mark_spec(&spec)).unwrap(), spec);
        // A colour that is not six hex digits is the port's failure, never
        // a value.
        for colour in ["0e8a1", "0e8a16f", "#0e8a1", "0e8a1g", ""] {
            let bad = crate::bindings::tehas::adapter::outcome::MarkSpec {
                name: "area: docs".into(),
                colour: Some(colour.into()),
                about: None,
            };
            assert_eq!(
                from::mark_spec(bad),
                Err(p::Outcome::Unread(p::Unread::Malformed)),
                "{colour:?}"
            );
        }

        let step = p::Step {
            note: Some("a note".into()),
            markers: vec![p::Marker::HoldCleared],
            unmark: vec![p::Mark::Epic],
            mark: vec![p::Mark::State(p::State::Running)],
            close: Some(p::CloseReason::Duplicate(p::TicketKey::Number(
                std::num::NonZeroU64::new(7).unwrap(),
            ))),
        };
        assert_eq!(from::step(to::step(&step)).unwrap(), step);
        let empty = p::Step::default();
        assert_eq!(from::step(to::step(&empty)).unwrap(), empty);

        let mut applied = p::Applied::default();
        applied.done = vec![p::StepPart::Note, p::StepPart::Close];
        assert_eq!(
            from::applied_step_part(to::applied_step_part(&applied)).unwrap(),
            applied
        );
        applied.stopped = Some((p::StepPart::Mark(p::Mark::Epic), p::Outcome::Forbidden));
        assert_eq!(
            from::applied_step_part(to::applied_step_part(&applied)).unwrap(),
            applied
        );

        let unprepared = {
            let mut u = p::Unprepared::new(p::Outcome::Refused(p::Refusal::Invalid));
            u.mark = Some(name());
            u
        };
        assert_eq!(
            from::unprepared(to::unprepared(&unprepared)).unwrap(),
            unprepared
        );
        let unprepared = p::Unprepared::new(p::Outcome::Spent {
            pool: p::Pool::Writes,
            until: p::At::new(10),
        });
        assert_eq!(
            from::unprepared(to::unprepared(&unprepared)).unwrap(),
            unprepared
        );

        let body = p::Body::Text("the text".into());
        assert_eq!(from::body(to::body(&body)).unwrap(), body);
        let body = p::Body::Summed(p::Sum {
            sha256: p::Sha256::new("0".repeat(64)).unwrap(),
            len: 42,
        });
        assert_eq!(from::body(to::body(&body)).unwrap(), body);
        // A sum that does not read is the port's failure, never a value.
        let bad = crate::bindings::tehas::adapter::outcome::Body::Summed(
            crate::bindings::tehas::adapter::outcome::Sum {
                sha256: "nope".into(),
                len: "007".into(),
            },
        );
        assert_eq!(
            from::body(bad),
            Err(p::Outcome::Unread(p::Unread::Malformed))
        );

        let edit = p::MarkerEdit {
            set: vec![p::Marker::HoldCleared],
            drop: vec![
                (
                    p::MarkerKind::Question,
                    Some(p::MarkerKey::new("k1").unwrap()),
                ),
                (p::MarkerKind::Blocked, None),
            ],
        };
        assert_eq!(from::marker_edit(to::marker_edit(&edit)).unwrap(), edit);
        let none = p::MarkerEdit::default();
        assert_eq!(from::marker_edit(to::marker_edit(&none)).unwrap(), none);

        let link = || p::WebLink::new("https://example.test/1").unwrap();
        let note = p::Posted::new(p::CommentId::new("c1"), link());
        assert_eq!(
            from::posted_comment_id(to::posted_comment_id(&note)).unwrap(),
            note
        );
        let filed = p::Posted::new(
            p::TicketKey::Number(std::num::NonZeroU64::new(3).unwrap()),
            link(),
        );
        assert_eq!(
            from::posted_ticket_key(to::posted_ticket_key(&filed)).unwrap(),
            filed
        );

        let new = p::NewTicket {
            title: "a ticket".into(),
            text: p::Body::Text("its text".into()),
            markers: vec![p::Marker::HoldCleared],
            marks: vec![p::Mark::Epic],
            kind: Some(p::Kind::Bug),
            priority: p::Priority::Urgent,
            target: Some(p::TargetId::new("t1")),
            parent: Some(p::TicketKey::Number(std::num::NonZeroU64::new(1).unwrap())),
        };
        assert_eq!(from::new_ticket(to::new_ticket(&new)).unwrap(), new);
        let bare = p::NewTicket {
            title: "bare".into(),
            text: p::Body::Text(String::new()),
            markers: vec![],
            marks: vec![],
            kind: None,
            priority: p::Priority::Normal,
            target: None,
            parent: None,
        };
        assert_eq!(from::new_ticket(to::new_ticket(&bare)).unwrap(), bare);

        for edit in [
            p::TargetEdit::Retitle("a title".into()),
            p::TargetEdit::Due(Some(p::At::new(1_900_000_000))),
            p::TargetEdit::Due(None),
            p::TargetEdit::Close,
            p::TargetEdit::Reopen,
        ] {
            assert_eq!(from::target_edit(to::target_edit(&edit)).unwrap(), edit);
        }
    }
}
