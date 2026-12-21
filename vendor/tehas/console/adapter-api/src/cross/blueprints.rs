//! The crossings the `blueprints` resource reaches: the blueprints' own
//! types, `to` and `from`, beside the ones the other handles already
//! cross. What the ports check when a value is made, `from` checks again.

/// The blueprints' types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{account, comment, marker, relation, took_comment};
    use tehas_ports as p;

    pub fn blueprint_no(v: p::BlueprintNo) -> String {
        v.get().to_string()
    }

    pub fn attachment(v: &p::Attachment) -> w::Attachment {
        w::Attachment {
            id: v.id.as_str().to_string(),
            link: v.link.as_str().to_string(),
            name: v.name.clone(),
            size: v.size.map(|n| n.to_string()),
        }
    }

    pub fn blueprint(v: &p::Blueprint) -> w::Blueprint {
        w::Blueprint {
            no: blueprint_no(v.no),
            title: v.title.clone(),
            body: v.body.clone(),
            raw: v.raw.clone(),
            open: v.open,
            author: v.author.as_ref().map(account),
            author_relation: v.author_relation.as_ref().map(relation),
            editor: v.editor.as_ref().map(account),
            created: v.created.secs(),
            edited: v.edited.map(|a| a.secs()),
            revision: v.revision.as_str().to_string(),
            markers: v.markers.iter().map(marker).collect(),
            comments: took_comment(&v.comments),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn blueprint_change(v: &p::BlueprintChange) -> w::BlueprintChange {
        w::BlueprintChange {
            no: blueprint_no(v.no),
            title: v.title.clone(),
            body: v.body.clone(),
            open: v.open,
            closed: v.closed.map(|a| a.secs()),
            revision: v.revision.as_str().to_string(),
        }
    }

    pub fn blueprint_delta(v: &p::BlueprintDelta) -> w::BlueprintDelta {
        w::BlueprintDelta {
            blueprints: v.blueprints.iter().map(blueprint_change).collect(),
            comments: v
                .comments
                .iter()
                .map(|(no, c)| (blueprint_no(*no), comment(c)))
                .collect(),
            next: v.next.as_str().to_string(),
            more: v.more,
        }
    }

    pub fn blueprint_hit(v: &p::BlueprintHit) -> w::BlueprintHit {
        w::BlueprintHit {
            no: blueprint_no(v.no),
            title: v.title.clone(),
            open: v.open,
        }
    }

    pub fn took_blueprint_hit(v: &p::Took<p::BlueprintHit>) -> w::TookBlueprintHit {
        w::TookBlueprintHit {
            items: v.items.iter().map(blueprint_hit).collect(),
            more: v.more,
        }
    }
}

/// The blueprints' types read back, each checked against what the ports'
/// own constructors demand.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{
        account, comment, decimal, list, marker, nonzero, relation, took_comment, web_link,
    };
    use tehas_ports as p;

    /// A blueprint's number, as its decimal text, never zero.
    pub fn blueprint_no(v: &str) -> p::Got<p::BlueprintNo> {
        nonzero(v).map(p::BlueprintNo::from)
    }

    pub fn attachment(v: w::Attachment) -> p::Got<p::Attachment> {
        let mut out = p::Attachment::new(p::AttachmentId::new(v.id), web_link(v.link)?);
        out.name = v.name;
        out.size = v.size.as_deref().map(decimal).transpose()?;
        Ok(out)
    }

    pub fn blueprint(v: w::Blueprint) -> p::Got<p::Blueprint> {
        let mut out = p::Blueprint::new(
            blueprint_no(&v.no)?,
            p::At::new(v.created),
            p::Revision::new(v.revision),
            web_link(v.link)?,
        );
        out.title = v.title;
        out.body = v.body;
        out.raw = v.raw;
        out.open = v.open;
        out.author = v.author.map(account).transpose()?;
        out.author_relation = v.author_relation.map(relation).transpose()?;
        out.editor = v.editor.map(account).transpose()?;
        out.edited = v.edited.map(p::At::new);
        out.markers = list(v.markers, marker)?;
        out.comments = took_comment(v.comments)?;
        Ok(out)
    }

    pub fn blueprint_change(v: w::BlueprintChange) -> p::Got<p::BlueprintChange> {
        let mut out = p::BlueprintChange::new(blueprint_no(&v.no)?, p::Revision::new(v.revision));
        out.title = v.title;
        out.body = v.body;
        out.open = v.open;
        out.closed = v.closed.map(p::At::new);
        Ok(out)
    }

    pub fn blueprint_delta(v: w::BlueprintDelta) -> p::Got<p::BlueprintDelta> {
        let mut out = p::BlueprintDelta::new(p::Cursor::new(v.next));
        out.blueprints = list(v.blueprints, blueprint_change)?;
        out.comments = list(v.comments, |(no, c)| Ok((blueprint_no(&no)?, comment(c)?)))?;
        out.more = v.more;
        Ok(out)
    }

    pub fn blueprint_hit(v: w::BlueprintHit) -> p::Got<p::BlueprintHit> {
        let mut out = p::BlueprintHit::new(blueprint_no(&v.no)?);
        out.title = v.title;
        out.open = v.open;
        Ok(out)
    }

    pub fn took_blueprint_hit(v: w::TookBlueprintHit) -> p::Got<p::Took<p::BlueprintHit>> {
        let mut out = p::Took::<p::BlueprintHit>::default();
        out.items = list(v.items, blueprint_hit)?;
        out.more = v.more;
        Ok(out)
    }
}

/// Each blueprints type crosses to the world's and back as itself.
#[cfg(test)]
mod tests {
    use super::{from, to};
    use tehas_ports as p;

    fn no(n: u64) -> p::BlueprintNo {
        p::BlueprintNo::new(n).unwrap()
    }

    fn link(n: u32) -> p::WebLink {
        p::WebLink::new(format!("https://example.test/{n}")).unwrap()
    }

    #[test]
    fn the_blueprint_types_cross_both_ways_as_themselves() {
        let mut file = p::Attachment::new(p::AttachmentId::new("a1"), link(1));
        file.name = Some("plan.pdf".into());
        file.size = Some(u64::MAX);
        assert_eq!(from::attachment(to::attachment(&file)).unwrap(), file);
        let pasted = p::Attachment::new(p::AttachmentId::new("a2"), link(2));
        assert_eq!(from::attachment(to::attachment(&pasted)).unwrap(), pasted);

        let mut comment = p::Comment::new(
            p::CommentId::new("c1"),
            p::At::new(5),
            p::Revision::new("r1"),
            link(3),
        );
        comment.body = "a comment".into();
        let mut bp = p::Blueprint::new(no(7), p::At::new(1), p::Revision::new("r7"), link(4));
        bp.title = "a plan".into();
        bp.body = "its body".into();
        bp.raw = Some("its body <!-- tehas -->".into());
        bp.open = true;
        bp.author = Some(p::Account::new(
            p::Realm::Issues,
            p::Login::new("ann"),
            p::AccountKind::Person,
        ));
        bp.author_relation = Some(p::Relation::Member);
        bp.editor = Some(p::Account::new(
            p::Realm::Issues,
            p::Login::new("bob"),
            p::AccountKind::Person,
        ));
        bp.edited = Some(p::At::new(9));
        bp.markers = vec![p::Marker::HoldCleared];
        bp.comments.items = vec![comment.clone()];
        bp.comments.more = true;
        assert_eq!(from::blueprint(to::blueprint(&bp)).unwrap(), bp);

        let mut change = p::BlueprintChange::new(no(7), p::Revision::new("r8"));
        change.title = "a plan".into();
        change.closed = Some(p::At::new(12));
        let mut delta = p::BlueprintDelta::new(p::Cursor::new("next"));
        delta.blueprints = vec![change];
        delta.comments = vec![(no(7), comment)];
        delta.more = true;
        assert_eq!(
            from::blueprint_delta(to::blueprint_delta(&delta)).unwrap(),
            delta
        );

        let mut hit = p::BlueprintHit::new(no(8));
        hit.title = "found".into();
        let mut took = p::Took::<p::BlueprintHit>::default();
        took.items = vec![hit];
        assert_eq!(
            from::took_blueprint_hit(to::took_blueprint_hit(&took)).unwrap(),
            took
        );
    }

    /// A number of zero, or one that is no decimal, is the port's failure,
    /// never a blueprint; so is a size that is no decimal.
    #[test]
    fn a_number_or_size_that_does_not_read_is_malformed() {
        let malformed = p::Outcome::Unread(p::Unread::Malformed);
        let mut hit = to::blueprint_hit(&p::BlueprintHit::new(no(1)));
        for bad in ["0", "007", "-1", "x"] {
            hit.no = bad.into();
            assert_eq!(
                from::blueprint_hit(hit.clone()),
                Err(malformed.clone()),
                "{bad}"
            );
        }
        let mut file = to::attachment(&p::Attachment::new(p::AttachmentId::new("a"), link(1)));
        file.size = Some("1e3".into());
        assert_eq!(from::attachment(file), Err(malformed));
    }
}
