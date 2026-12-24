//! The crossings the `code-host-writes` resource reaches: the write's own
//! types, `to` and `from`, and the merge ways the code host's read
//! answers for its merges, beside the ones `code-host` and the ticket
//! writes already cross. What the ports check when a value is made,
//! `from` checks again. The files a write sends are not among them: the
//! adapter reads them through `blobs`, by the sums the call names.

/// What a site named in a done merge's answer that is not the branch it
/// was to delete. The merge may be done all the same, so the caller hears
/// `Unread` ([`Misnamed::outcome`]) and the host's log says which it was
/// ([`crate::blobs::Given::misnamed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Misnamed {
    /// Text git refuses as a branch's name. The text is not kept: it is
    /// whatever the component wrote.
    NoBranch,
    /// A branch, and not the change's own.
    Another(tehas_ports::Branch),
    /// A branch, where none was to be deleted.
    NotAsked(tehas_ports::Branch),
}

impl Misnamed {
    /// What the caller hears: the answer could not be read. It settles the
    /// write by a read of the change and sends no merge on this answer.
    pub fn outcome(&self) -> tehas_ports::Outcome {
        tehas_ports::Outcome::Unread(match self {
            Misnamed::NoBranch => tehas_ports::Unread::Malformed,
            Misnamed::Another(_) | Misnamed::NotAsked(_) => tehas_ports::Unread::Inconsistent,
        })
    }
}

/// The write's types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{blueprint_no, body, outcome, sum};
    use tehas_ports as p;

    pub fn applied_proposal_part(a: &p::Applied<p::ProposalPart>) -> w::AppliedProposalPart {
        w::AppliedProposalPart {
            done: a.done.iter().map(|x| proposal_part(*x)).collect(),
            stopped: a
                .stopped
                .as_ref()
                .map(|(part, o)| (proposal_part(*part), outcome(o))),
        }
    }

    pub fn merge_how(v: p::MergeHow) -> w::MergeHow {
        match v {
            p::MergeHow::Merge => w::MergeHow::Merge,
            p::MergeHow::Squash => w::MergeHow::Squash,
            p::MergeHow::Rebase => w::MergeHow::Rebase,
            p::MergeHow::Site => w::MergeHow::Site,
            _ => w::MergeHow::Unknown,
        }
    }

    pub fn merge_ways(v: p::MergeWays) -> w::MergeWays {
        w::MergeWays {
            merge: v.merge,
            squash: v.squash,
            rebase: v.rebase,
        }
    }

    pub fn new_change(v: &p::NewChange) -> w::NewChange {
        w::NewChange {
            head: v.head.as_str().to_string(),
            base: v.base.as_str().to_string(),
            title: v.title.clone(),
            body: body(&v.body),
            draft: v.draft,
            closes: v.closes.iter().map(|n| blueprint_no(*n)).collect(),
        }
    }

    pub fn posted_change_no(v: &p::Posted<p::ChangeNo>) -> w::PostedChangeNo {
        w::PostedChangeNo {
            id: v.id.get().to_string(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn proposal(v: &p::Proposal) -> w::Proposal {
        w::Proposal {
            base: v.base.as_str().to_string(),
            branch: v.branch.as_str().to_string(),
            files: v
                .files
                .iter()
                .map(|(path, s)| (path.as_str().to_string(), sum(s)))
                .collect(),
            message: v.message.clone(),
            change: new_change(&v.change),
            takeover: takeover(&v.takeover),
        }
    }

    pub fn proposal_part(v: p::ProposalPart) -> w::ProposalPart {
        match v {
            p::ProposalPart::Branch => w::ProposalPart::Branch,
            p::ProposalPart::Commit => w::ProposalPart::Commit,
            p::ProposalPart::Change => w::ProposalPart::Change,
        }
    }

    pub fn proposed(v: &p::Proposed) -> w::Proposed {
        w::Proposed {
            change: posted_change_no(&v.change),
            head: v.head.as_str().to_string(),
        }
    }

    pub fn takeover(v: &p::Takeover) -> w::Takeover {
        match v {
            p::Takeover::Never => w::Takeover::Never,
            p::Takeover::OwnWithoutChange => w::Takeover::OwnWithoutChange,
            p::Takeover::SameShape { message } => w::Takeover::SameShape(w::TakeoverSameShape {
                message: message.clone(),
            }),
            _ => w::Takeover::Unknown,
        }
    }
}

/// The write's types read back, each checked against what the ports' own
/// constructors demand.
pub mod from {
    use super::Misnamed;
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{
        blueprint_no, body, list, nonzero, outcome, sum, web_link, MALFORMED,
    };
    use tehas_ports as p;

    fn branch(text: String) -> p::Got<p::Branch> {
        p::Branch::new(text).map_err(|_| MALFORMED)
    }

    fn commit(text: String) -> p::Got<p::CommitId> {
        p::CommitId::new(text).map_err(|_| MALFORMED)
    }

    pub fn applied_proposal_part(a: w::AppliedProposalPart) -> p::Got<p::Applied<p::ProposalPart>> {
        let mut out = p::Applied::default();
        out.done = a.done.into_iter().map(proposal_part).collect();
        out.stopped = a.stopped.map(|(part, o)| (proposal_part(part), outcome(o)));
        Ok(out)
    }

    /// The answer of a merge that was asked to delete the change's branch
    /// `dropped`, or, with none, to delete nothing: that branch, where it
    /// still stands, or none. The site says the merge is done, so any
    /// other name is no refusal and no plain none either: it is
    /// [`Misnamed`], unread to the caller, who reads the change to know.
    pub fn left_branch(
        named: Option<String>,
        dropped: Option<&p::Branch>,
    ) -> Result<Option<p::Branch>, Misnamed> {
        let Some(named) = named else {
            return Ok(None);
        };
        let named = branch(named).map_err(|_| Misnamed::NoBranch)?;
        match dropped {
            Some(own) if *own == named => Ok(Some(named)),
            Some(_) => Err(Misnamed::Another(named)),
            None => Err(Misnamed::NotAsked(named)),
        }
    }

    pub fn merge_how(v: w::MergeHow) -> p::MergeHow {
        match v {
            w::MergeHow::Merge => p::MergeHow::Merge,
            w::MergeHow::Squash => p::MergeHow::Squash,
            w::MergeHow::Rebase => p::MergeHow::Rebase,
            w::MergeHow::Site => p::MergeHow::Site,
            w::MergeHow::Unknown => p::MergeHow::Unknown,
        }
    }

    pub fn merge_ways(v: w::MergeWays) -> p::Got<p::MergeWays> {
        let mut out = p::MergeWays::new();
        (out.merge, out.squash, out.rebase) = (v.merge, v.squash, v.rebase);
        Ok(out)
    }

    pub fn new_change(v: w::NewChange) -> p::Got<p::NewChange> {
        Ok(p::NewChange {
            head: branch(v.head)?,
            base: branch(v.base)?,
            title: v.title,
            body: body(v.body)?,
            draft: v.draft,
            closes: list(v.closes, |n| blueprint_no(&n))?,
        })
    }

    pub fn posted_change_no(v: w::PostedChangeNo) -> p::Got<p::Posted<p::ChangeNo>> {
        Ok(p::Posted::new(
            p::ChangeNo::from(nonzero(&v.id)?),
            web_link(v.link)?,
        ))
    }

    pub fn proposal(v: w::Proposal) -> p::Got<p::Proposal> {
        Ok(p::Proposal {
            base: commit(v.base)?,
            branch: branch(v.branch)?,
            files: list(v.files, |(path, s)| {
                Ok((p::RepoPath::new(path).map_err(|_| MALFORMED)?, sum(s)?))
            })?,
            message: v.message,
            change: new_change(v.change)?,
            takeover: takeover(v.takeover),
        })
    }

    pub fn proposal_part(v: w::ProposalPart) -> p::ProposalPart {
        match v {
            w::ProposalPart::Branch => p::ProposalPart::Branch,
            w::ProposalPart::Commit => p::ProposalPart::Commit,
            w::ProposalPart::Change => p::ProposalPart::Change,
        }
    }

    pub fn proposed(v: w::Proposed) -> p::Got<p::Proposed> {
        Ok(p::Proposed::new(
            posted_change_no(v.change)?,
            commit(v.head)?,
        ))
    }

    pub fn takeover(v: w::Takeover) -> p::Takeover {
        match v {
            w::Takeover::Never => p::Takeover::Never,
            w::Takeover::OwnWithoutChange => p::Takeover::OwnWithoutChange,
            w::Takeover::SameShape(s) => p::Takeover::SameShape { message: s.message },
            w::Takeover::Unknown => p::Takeover::Unknown,
        }
    }
}

/// Each write type crosses to the world's and back as itself.
#[cfg(test)]
mod tests {
    use super::{from, to, Misnamed};
    use tehas_ports as p;

    fn sum() -> p::Sum {
        p::Sum {
            sha256: p::Sha256::new("ab".repeat(32)).unwrap(),
            len: 6,
        }
    }

    fn new_change() -> p::NewChange {
        p::NewChange {
            head: p::Branch::new("bump").unwrap(),
            base: p::Branch::new("main").unwrap(),
            title: "Bump".into(),
            body: p::Body::Text("A bump.".into()),
            draft: true,
            closes: vec![p::BlueprintNo::new(7).unwrap()],
        }
    }

    #[test]
    fn the_code_host_write_types_cross_both_ways_as_themselves() {
        let commit = p::CommitId::new("a".repeat(40)).unwrap();
        for takeover in [
            p::Takeover::Never,
            p::Takeover::OwnWithoutChange,
            p::Takeover::SameShape {
                message: "Bump\n".into(),
            },
            p::Takeover::Unknown,
        ] {
            let proposal = p::Proposal {
                base: commit.clone(),
                branch: p::Branch::new("bump").unwrap(),
                files: vec![(p::RepoPath::new("VERSION").unwrap(), sum())],
                message: "Bump the version".into(),
                change: new_change(),
                takeover,
            };
            assert_eq!(from::proposal(to::proposal(&proposal)).unwrap(), proposal);
        }
        let posted = p::Posted::new(
            p::ChangeNo::new(51).unwrap(),
            p::WebLink::new("https://example.test/51").unwrap(),
        );
        let proposed = p::Proposed::new(posted.clone(), commit.clone());
        assert_eq!(from::proposed(to::proposed(&proposed)).unwrap(), proposed);
        let mut applied = p::Applied::default();
        applied.done = vec![p::ProposalPart::Branch, p::ProposalPart::Commit];
        applied.stopped = Some((p::ProposalPart::Change, p::Outcome::Forbidden));
        assert_eq!(
            from::applied_proposal_part(to::applied_proposal_part(&applied)).unwrap(),
            applied
        );
        for how in [
            p::MergeHow::Merge,
            p::MergeHow::Squash,
            p::MergeHow::Rebase,
            p::MergeHow::Site,
            p::MergeHow::Unknown,
        ] {
            assert_eq!(from::merge_how(to::merge_how(how)), how);
        }
        assert_eq!(
            from::posted_change_no(to::posted_change_no(&posted)).unwrap(),
            posted
        );
    }

    /// The merge is done wherever the site answers so: the change's own
    /// branch is the answer, and any other name is unread, never a refusal
    /// and never a none.
    #[test]
    fn only_the_changes_own_branch_is_an_answer_and_any_other_name_is_unread() {
        let work = p::Branch::new("work").unwrap();
        let named = |s: &str| Some(s.to_string());
        let branch = |s: &str| p::Branch::new(s).unwrap();
        assert_eq!(from::left_branch(None, None), Ok(None));
        assert_eq!(from::left_branch(None, Some(&work)), Ok(None));
        assert_eq!(
            from::left_branch(named("work"), Some(&work)),
            Ok(Some(work.clone()))
        );
        for bad in ["", "a branch", "../work", "-work"] {
            for dropped in [Some(&work), None] {
                assert_eq!(
                    from::left_branch(named(bad), dropped),
                    Err(Misnamed::NoBranch),
                    "{bad:?}"
                );
            }
        }
        for other in ["main", "Work"] {
            assert_eq!(
                from::left_branch(named(other), Some(&work)),
                Err(Misnamed::Another(branch(other)))
            );
        }
        assert_eq!(
            from::left_branch(named("work"), None),
            Err(Misnamed::NotAsked(work.clone()))
        );
        for (why, unread) in [
            (Misnamed::NoBranch, p::Unread::Malformed),
            (Misnamed::Another(work.clone()), p::Unread::Inconsistent),
            (Misnamed::NotAsked(work), p::Unread::Inconsistent),
        ] {
            assert_eq!(why.outcome(), p::Outcome::Unread(unread));
        }
    }

    #[test]
    fn a_code_host_write_value_that_does_not_read_is_malformed() {
        let malformed = Err(p::Outcome::Unread(p::Unread::Malformed));
        let malformed_unit: Result<(), p::Outcome> = Err(p::Outcome::Unread(p::Unread::Malformed));
        let posted = p::Posted::new(
            p::ChangeNo::new(51).unwrap(),
            p::WebLink::new("https://example.test/51").unwrap(),
        );
        let mut bad = to::posted_change_no(&posted);
        bad.id = "0".into();
        assert_eq!(from::posted_change_no(bad), malformed);
        let proposed = p::Proposed::new(posted, p::CommitId::new("a".repeat(40)).unwrap());
        let mut bad = to::proposed(&proposed);
        bad.head = "not a commit".into();
        assert_eq!(from::proposed(bad).map(|_| ()), malformed_unit);
        let mut bad = to::new_change(&new_change());
        bad.head = String::new();
        assert_eq!(from::new_change(bad).map(|_| ()), malformed_unit);
    }
}
