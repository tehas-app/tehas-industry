//! The crossings the `code-host-writes` resource reaches: the write's own
//! types, `to` and `from`, beside the ones `code-host` and the ticket
//! writes already cross. What the ports check when a value is made,
//! `from` checks again. The files a write sends are not among them: the
//! adapter reads them through `blobs`, by the sums the call names.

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

    pub fn new_release(v: &p::NewRelease) -> w::NewRelease {
        w::NewRelease {
            tag: v.tag.as_str().to_string(),
            title: v.title.clone(),
            notes: body(&v.notes),
            draft: v.draft,
            prerelease: v.prerelease,
        }
    }

    pub fn posted_change_no(v: &p::Posted<p::ChangeNo>) -> w::PostedChangeNo {
        w::PostedChangeNo {
            id: v.id.get().to_string(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn posted_release_id(v: &p::Posted<p::ReleaseId>) -> w::PostedReleaseId {
        w::PostedReleaseId {
            id: v.id.as_str().to_string(),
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

    pub fn status(v: &p::Status) -> w::Status {
        w::Status {
            name: v.name.clone(),
            state: status_state(v.state),
            about: v.about.clone(),
            link: v.link.as_ref().map(|l| l.as_str().to_string()),
        }
    }

    pub fn status_state(v: p::StatusState) -> w::StatusState {
        match v {
            p::StatusState::Pending => w::StatusState::Pending,
            p::StatusState::Passed => w::StatusState::Passed,
            p::StatusState::Failed => w::StatusState::Failed,
            p::StatusState::Errored => w::StatusState::Errored,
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

    pub fn merge_how(v: w::MergeHow) -> p::MergeHow {
        match v {
            w::MergeHow::Merge => p::MergeHow::Merge,
            w::MergeHow::Squash => p::MergeHow::Squash,
            w::MergeHow::Rebase => p::MergeHow::Rebase,
            w::MergeHow::Site => p::MergeHow::Site,
            w::MergeHow::Unknown => p::MergeHow::Unknown,
        }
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

    pub fn new_release(v: w::NewRelease) -> p::Got<p::NewRelease> {
        Ok(p::NewRelease {
            tag: p::TagName::new(v.tag).map_err(|_| MALFORMED)?,
            title: v.title,
            notes: body(v.notes)?,
            draft: v.draft,
            prerelease: v.prerelease,
        })
    }

    pub fn posted_change_no(v: w::PostedChangeNo) -> p::Got<p::Posted<p::ChangeNo>> {
        Ok(p::Posted::new(
            p::ChangeNo::from(nonzero(&v.id)?),
            web_link(v.link)?,
        ))
    }

    pub fn posted_release_id(v: w::PostedReleaseId) -> p::Got<p::Posted<p::ReleaseId>> {
        Ok(p::Posted::new(p::ReleaseId::new(v.id), web_link(v.link)?))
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

    pub fn status(v: w::Status) -> p::Got<p::Status> {
        Ok(p::Status {
            name: v.name,
            state: status_state(v.state),
            about: v.about,
            link: v.link.map(web_link).transpose()?,
        })
    }

    pub fn status_state(v: w::StatusState) -> p::StatusState {
        match v {
            w::StatusState::Pending => p::StatusState::Pending,
            w::StatusState::Passed => p::StatusState::Passed,
            w::StatusState::Failed => p::StatusState::Failed,
            w::StatusState::Errored => p::StatusState::Errored,
        }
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
    use super::{from, to};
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
        for state in [
            p::StatusState::Pending,
            p::StatusState::Passed,
            p::StatusState::Failed,
            p::StatusState::Errored,
        ] {
            let status = p::Status {
                name: "gate".into(),
                state,
                about: "one line".into(),
                link: Some(p::WebLink::new("https://example.test/run").unwrap()),
            };
            assert_eq!(from::status(to::status(&status)).unwrap(), status);
        }
        let release = p::NewRelease {
            tag: p::TagName::new("v2.1.0").unwrap(),
            title: "2.1.0".into(),
            notes: p::Body::Summed(sum()),
            draft: true,
            prerelease: false,
        };
        assert_eq!(
            from::new_release(to::new_release(&release)).unwrap(),
            release
        );
        let made = p::Posted::new(
            p::ReleaseId::new("r1".to_string()),
            p::WebLink::new("https://example.test/r1").unwrap(),
        );
        assert_eq!(
            from::posted_release_id(to::posted_release_id(&made)).unwrap(),
            made
        );
        assert_eq!(
            from::posted_change_no(to::posted_change_no(&posted)).unwrap(),
            posted
        );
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
