//! The plugin record (#1760, spec `2026-12-07-plugin-page.md`, "The
//! record"): each person's yes for what a plugin may do on one factory, and
//! the carries that move it to a moved pin, only ever added to.
//!
//! A person is named by the account id, never the login. A record's set is
//! the grant words or the origins: a grant or origin record holds the whole
//! set at its commit, and a carry the whole set of the record it names, found
//! by following `from` back to the first grant or origin record. Of the
//! records that hold one set at one commit, the newest is in force and the
//! older ones count for nothing.
//!
//! A yes is bound to its time as well as to its commit: when a pin moves
//! from one commit to another, only a record written after the set in force
//! at the old commit answers the move. So a yes left at a commit the pin
//! moved away from is never taken as the admin's answer when the pin comes
//! back to that commit.
//!
//! Industry's own state keeps the records; the plugin page writes a
//! person's yes and the push reads what is in force. Neither is built yet,
//! so nothing calls this outside its tests.

/// What a record says (spec, "The record": `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A person approved a third-party commit's `dist/` at its hash.
    Code,
    /// The grant words given at a commit, the whole set.
    Grant,
    /// The origins named at a commit, the whole set.
    Origin,
    /// Industry moved a set to a moved pin's commit, narrowed.
    Carry,
    /// The plugin turned on.
    On,
    /// The plugin turned off.
    Off,
}

/// Which of a factory's two sets for a plugin at a commit a record holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Set {
    /// The grant words.
    Grant,
    /// The origins.
    Origin,
}

/// Who wrote a record (spec, "The record": `who`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    /// A person, by the account id, never the login.
    Account(u64),
    /// The signed list, for a vetted auto-approval: its serial and signature.
    List {
        /// The accepted list's serial.
        serial: u64,
        /// The list's signature as accepted.
        signature: String,
    },
    /// Industry, for a carry only.
    Industry,
}

/// A record as asked for; [`Records::add`] gives it its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct New {
    pub(crate) factory: String,
    pub(crate) plugin: String,
    pub(crate) kind: Kind,
    /// The full commit the yes is for.
    pub(crate) commit: String,
    /// The `dist/` hash, a code record's only, and there required.
    pub(crate) dist_sha256: Option<String>,
    /// The grant words or the origins; for a carry, the words it carries.
    pub(crate) words: Vec<String>,
    /// A carry's only, and there required: the record it carries.
    pub(crate) from: Option<u64>,
    pub(crate) who: Who,
    /// Seconds since the epoch.
    pub(crate) when: i64,
}

/// A record as kept: what was asked, with its own number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    /// The record's own number, never reused.
    pub(crate) id: u64,
    pub(crate) new: New,
}

/// Every record, in the order written; the store is only added to.
#[derive(Debug, Default)]
pub(crate) struct Records {
    all: Vec<Record>,
}

impl Records {
    /// Adds `new` and gives its id, or says why it is refused. Nothing is
    /// ever changed or taken out: a withdrawal is a newer record.
    pub(crate) fn add(&mut self, new: New) -> Result<u64, String> {
        self.refusal(&new).map_or(Ok(()), Err)?;
        let id = self.all.last().map_or(1, |r| r.id + 1);
        self.all.push(Record { id, new });
        Ok(id)
    }

    /// Why `new` cannot be added, if it cannot.
    fn refusal(&self, new: &New) -> Option<String> {
        if !crate::is_commit(&new.commit) {
            return Some("commit is not a full commit, 40 lower-case hex digits".to_owned());
        }
        match (new.kind, &new.dist_sha256) {
            (Kind::Code, None) => return Some("a code record needs the dist/ hash".to_owned()),
            (Kind::Code, Some(h)) if !is_sha256(h) => {
                return Some("dist/ hash is not 64 lower-case hex digits".to_owned());
            }
            (Kind::Code, Some(_)) => {}
            (_, Some(_)) => return Some("only a code record holds a dist/ hash".to_owned()),
            (_, None) => {}
        }
        let words: Vec<&String> = new.words.iter().collect();
        if words
            .iter()
            .enumerate()
            .any(|(i, w)| words[..i].contains(w))
        {
            return Some("a word is written twice".to_owned());
        }
        match (new.kind, &new.who) {
            (Kind::Carry, Who::Industry) => {}
            (Kind::Carry, _) => return Some("a carry is industry's, never a person's".to_owned()),
            (_, Who::Industry) => {
                return Some(
                    "industry never grants on its own; only a carry is industry's".to_owned(),
                );
            }
            (Kind::Code, Who::List { .. }) => {}
            (_, Who::List { .. }) => {
                return Some("the signed list approves code only".to_owned());
            }
            (_, Who::Account(_)) => {}
        }
        match (new.kind, new.from) {
            (Kind::Carry, None) => Some("a carry names the record it carries".to_owned()),
            (Kind::Carry, Some(from)) => self.carry_refusal(new, from),
            (_, Some(_)) => Some("only a carry names a record it carries".to_owned()),
            (_, None) => None,
        }
    }

    /// Why a carry of record `from` cannot be added: the record must be the
    /// one in force for its set at its commit, of the same factory and
    /// plugin, at another commit, and the carry holds none of its words more.
    fn carry_refusal(&self, new: &New, from: u64) -> Option<String> {
        let Some(carried) = self.get(from) else {
            return Some(format!(
                "a carry names record {from}, which is not on the record"
            ));
        };
        let Some(set) = self.set_of(carried) else {
            return Some("a carry carries a grant, origin or carry record only".to_owned());
        };
        if carried.new.factory != new.factory || carried.new.plugin != new.plugin {
            return Some("a carry stays with its factory and plugin".to_owned());
        }
        if carried.new.commit == new.commit {
            return Some("a carry moves a set to another commit".to_owned());
        }
        let in_force = self.in_force(&new.factory, &new.plugin, &carried.new.commit, set);
        if in_force.map(|r| r.id) != Some(from) {
            return Some("a carry copies only the record in force at its commit".to_owned());
        }
        if new.words.iter().any(|w| !carried.new.words.contains(w)) {
            return Some("a carry holds a word the record it carries does not".to_owned());
        }
        None
    }

    fn get(&self, id: u64) -> Option<&Record> {
        self.all.iter().find(|r| r.id == id)
    }

    /// The set `r` holds: its own for a grant or origin record, and for a
    /// carry that of the first grant or origin record its `from` leads to.
    fn set_of(&self, r: &Record) -> Option<Set> {
        let mut r = r;
        loop {
            match r.new.kind {
                Kind::Grant => return Some(Set::Grant),
                Kind::Origin => return Some(Set::Origin),
                Kind::Carry => r = self.get(r.new.from?)?,
                Kind::Code | Kind::On | Kind::Off => return None,
            }
        }
    }

    /// The records of `set` for `factory`'s `plugin` at `commit`, oldest
    /// first.
    fn holding(&self, factory: &str, plugin: &str, commit: &str, set: Set) -> Vec<&Record> {
        self.all
            .iter()
            .filter(|r| {
                r.new.factory == factory
                    && r.new.plugin == plugin
                    && r.new.commit == commit
                    && self.set_of(r) == Some(set)
            })
            .collect()
    }

    /// The record in force for `set` at `commit`, the newest that holds it;
    /// its words are the set. None when no record holds it.
    pub(crate) fn in_force(
        &self,
        factory: &str,
        plugin: &str,
        commit: &str,
        set: Set,
    ) -> Option<&Record> {
        self.holding(factory, plugin, commit, set).pop()
    }

    /// The record that answers a move of `set` from commit `from` to commit
    /// `to`: the newest at `to` written after the one in force at `from`. A
    /// record at `to` from before the pin moved away from it is stale and
    /// never answers (the build note of #1760). None while nothing answers,
    /// and the lines keep naming `from`.
    pub(crate) fn answer(
        &self,
        factory: &str,
        plugin: &str,
        set: Set,
        from: &str,
        to: &str,
    ) -> Option<&Record> {
        let after = self
            .in_force(factory, plugin, from, set)
            .map_or(0, |r| r.id);
        self.holding(factory, plugin, to, set)
            .into_iter()
            .rfind(|r| r.id > after)
    }

    /// Whether the factory turns `plugin` on: the newest on or off record
    /// for the pair answers, and no record means off, as a listed plugin
    /// reaches every factory off (spec `2026-12-07-plugin-page.md`, "The
    /// available list").
    pub(crate) fn is_on(&self, factory: &str, plugin: &str) -> bool {
        self.all
            .iter()
            .rev()
            .find(|r| {
                (r.new.kind == Kind::On || r.new.kind == Kind::Off)
                    && r.new.factory == factory
                    && r.new.plugin == plugin
            })
            .is_some_and(|r| r.new.kind == Kind::On)
    }

    /// One factory's plugin state for the push: what it turns on, and the
    /// grant words and the origins in force at each plugin's pin. `pins`
    /// maps a listed plugin's name to the commit its entry holds; the
    /// records are asked only at those commits, so a line traces to a
    /// record at the commit it names (spec, "What each factory runs").
    /// The move rule of [`Records::answer`] holds, asked of `answer`
    /// itself ([`Records::at_pin`]): a record left at a commit the pin
    /// moved away from is stale and counts for nothing when the pin comes
    /// back, whether a carry or a fresh yes answered the move, until a
    /// newer yes answers the return.
    pub(crate) fn plugin_state(
        &self,
        factory: &str,
        pins: &std::collections::BTreeMap<String, String>,
    ) -> crate::PluginState {
        let mut state = crate::PluginState::default();
        for (name, commit) in pins {
            if self.is_on(factory, name) {
                state.on.insert(name.clone());
            }
            if let Some(r) = self.at_pin(factory, name, commit, Set::Grant) {
                state.grants.insert(name.clone(), r.new.words.clone());
            }
            if let Some(r) = self.at_pin(factory, name, commit, Set::Origin) {
                state.origins.insert(name.clone(), r.new.words.clone());
            }
        }
        state
    }

    /// The record of `set` in force for the push at the pin `commit`, by
    /// the move rule of [`Records::answer`] itself: the newest record of
    /// the set at another commit, a grant, an origin or a carry alike,
    /// marks the commit the pin moved from last, and only a record that
    /// answers the move from there counts. With no record at another
    /// commit the pin never moved, and the record in force there holds.
    fn at_pin(&self, factory: &str, plugin: &str, commit: &str, set: Set) -> Option<&Record> {
        let left = self.all.iter().rev().find(|r| {
            r.new.factory == factory
                && r.new.plugin == plugin
                && r.new.commit != commit
                && self.set_of(r) == Some(set)
        });
        match left {
            Some(l) => self.answer(factory, plugin, set, &l.new.commit, commit),
            None => self.in_force(factory, plugin, commit, set),
        }
    }

    /// The code approval for `factory`'s `plugin` at exactly `commit` and
    /// `dist_sha256`, the newest, if there is one: bytes that do not hash to
    /// what was approved have none.
    pub(crate) fn approved(
        &self,
        factory: &str,
        plugin: &str,
        commit: &str,
        dist_sha256: &str,
    ) -> Option<&Record> {
        self.all.iter().rev().find(|r| {
            r.new.kind == Kind::Code
                && r.new.factory == factory
                && r.new.plugin == plugin
                && r.new.commit == commit
                && r.new.dist_sha256.as_deref() == Some(dist_sha256)
        })
    }
}

/// Whether `s` is a sha256 as the review prints it: 64 lower-case hex digits.
fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const C1: &str = "1111111111111111111111111111111111111111";
    const C2: &str = "2222222222222222222222222222222222222222";
    const DIST: &str = "abababababababababababababababababababababababababababababababab";

    fn new(kind: Kind, commit: &str, words: &[&str], who: Who) -> New {
        New {
            factory: "acme-web".to_owned(),
            plugin: "review".to_owned(),
            kind,
            commit: commit.to_owned(),
            dist_sha256: None,
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            from: None,
            who,
            when: 1_800_000_000,
        }
    }

    fn grant(commit: &str, words: &[&str]) -> New {
        new(Kind::Grant, commit, words, Who::Account(4_242))
    }

    fn origin(commit: &str, words: &[&str]) -> New {
        new(Kind::Origin, commit, words, Who::Account(4_242))
    }

    fn carry(commit: &str, words: &[&str], from: u64) -> New {
        New {
            from: Some(from),
            ..new(Kind::Carry, commit, words, Who::Industry)
        }
    }

    fn words(r: Option<&Record>) -> Option<Vec<&str>> {
        r.map(|r| r.new.words.iter().map(String::as_str).collect())
    }

    fn force<'a>(records: &'a Records, commit: &str, set: Set) -> Option<Vec<&'a str>> {
        words(records.in_force("acme-web", "review", commit, set))
    }

    #[test]
    fn ids_are_given_in_order_and_never_reused() {
        let mut records = Records::default();
        assert_eq!(records.add(grant(C1, &["view"])), Ok(1));
        assert!(records.add(grant("v1.0.0", &["view"])).is_err());
        assert_eq!(records.add(grant(C1, &["view", "menu"])), Ok(2));
        assert_eq!(records.all.len(), 2);
    }

    #[test]
    fn the_newest_record_of_a_set_at_a_commit_is_in_force_and_records_never_add_up() {
        let mut records = Records::default();
        records.add(grant(C1, &["view", "menu"])).unwrap();
        records.add(origin(C1, &["https://a.example"])).unwrap();
        assert_eq!(force(&records, C1, Set::Grant), Some(vec!["view", "menu"]));
        // A withdrawal is a newer record with fewer words; the older one
        // counts for nothing, and the origins are their own set.
        records.add(grant(C1, &["view"])).unwrap();
        assert_eq!(force(&records, C1, Set::Grant), Some(vec!["view"]));
        assert_eq!(
            force(&records, C1, Set::Origin),
            Some(vec!["https://a.example"])
        );
        assert_eq!(force(&records, C2, Set::Grant), None);
    }

    #[test]
    fn a_carry_copies_only_the_record_in_force_narrowed_and_traces_to_the_first_record() {
        let mut records = Records::default();
        let old = records.add(grant(C1, &["view", "menu"])).unwrap();
        let now = records.add(grant(C1, &["view"])).unwrap();
        assert!(
            records.add(carry(C2, &["view"], old)).is_err(),
            "carried a superseded record"
        );
        assert!(
            records.add(carry(C2, &["view", "menu"], now)).is_err(),
            "carried a word taken back"
        );
        assert!(
            records.add(carry(C1, &["view"], now)).is_err(),
            "carried to its own commit"
        );
        let moved = records.add(carry(C2, &["view"], now)).unwrap();
        assert_eq!(force(&records, C2, Set::Grant), Some(vec!["view"]));
        assert_eq!(force(&records, C2, Set::Origin), None);
        // A carry of a carry holds the set of the first grant record.
        let c3 = "3333333333333333333333333333333333333333";
        records.add(carry(c3, &[], moved)).unwrap();
        assert_eq!(force(&records, c3, Set::Grant), Some(vec![]));
    }

    #[test]
    fn a_person_is_an_account_id_and_a_carry_is_industrys_alone() {
        let mut records = Records::default();
        let given = records.add(grant(C1, &["view"])).unwrap();
        assert!(
            records
                .add(new(Kind::Grant, C1, &["view"], Who::Industry))
                .is_err()
        );
        let by_person = New {
            who: Who::Account(4_242),
            ..carry(C2, &["view"], given)
        };
        assert!(records.add(by_person).is_err());
        let listed = Who::List {
            serial: 7,
            signature: "sig".to_owned(),
        };
        assert!(
            records
                .add(new(Kind::Grant, C1, &["view"], listed))
                .is_err()
        );
        let record = records
            .in_force("acme-web", "review", C1, Set::Grant)
            .unwrap();
        assert_eq!(record.new.who, Who::Account(4_242));
    }

    /// On and off are a person's records and touch neither set.
    #[test]
    fn on_and_off_are_a_persons_and_hold_no_set() {
        let mut records = Records::default();
        records.add(grant(C1, &["view"])).unwrap();
        let on = records
            .add(new(Kind::On, C1, &[], Who::Account(4_242)))
            .unwrap();
        assert!(records.add(new(Kind::Off, C1, &[], Who::Industry)).is_err());
        records
            .add(new(Kind::Off, C1, &[], Who::Account(4_242)))
            .unwrap();
        assert_eq!(force(&records, C1, Set::Grant), Some(vec!["view"]));
        assert!(
            records.add(carry(C2, &[], on)).is_err(),
            "carried an on record"
        );
    }

    #[test]
    fn a_code_approval_binds_its_commit_and_dist_hash() {
        let mut records = Records::default();
        assert!(
            records
                .add(new(Kind::Code, C1, &[], Who::Account(4_242)))
                .is_err()
        );
        let with = |h: &str| New {
            dist_sha256: Some(h.to_owned()),
            ..new(Kind::Code, C1, &[], Who::Account(4_242))
        };
        assert!(records.add(with("ABAB")).is_err());
        records.add(with(DIST)).unwrap();
        assert!(records.approved("acme-web", "review", C1, DIST).is_some());
        let other = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";
        assert!(records.approved("acme-web", "review", C1, other).is_none());
        assert!(records.approved("acme-web", "review", C2, DIST).is_none());
        let grant_with_hash = New {
            dist_sha256: Some(DIST.to_owned()),
            ..grant(C1, &["view"])
        };
        assert!(records.add(grant_with_hash).is_err());
    }

    #[test]
    fn a_yes_written_after_the_move_answers_it() {
        let mut records = Records::default();
        records.add(grant(C1, &["view"])).unwrap();
        // C2 asks more: no carry, the lines keep C1 until the admin's yes.
        assert!(
            records
                .answer("acme-web", "review", Set::Grant, C1, C2)
                .is_none()
        );
        records.add(grant(C2, &["view", "menu"])).unwrap();
        let yes = records.answer("acme-web", "review", Set::Grant, C1, C2);
        assert_eq!(words(yes), Some(vec!["view", "menu"]));
    }

    /// The build note of #1760: a yes at C1 from before the pin moved away
    /// is stale, and never the admin's answer when the pin returns to C1.
    #[test]
    fn a_stale_yes_is_never_the_answer_when_the_pin_returns() {
        let mut records = Records::default();
        let first = records.add(grant(C1, &["view", "menu"])).unwrap();
        // The pin moves to C2, which asks less: a carry, and the lines move.
        records.add(carry(C2, &["view"], first)).unwrap();
        // The pin returns to C1, which asks "menu" again: the old yes at C1
        // is in force there by the plain rule, yet it does not answer.
        assert!(
            records
                .answer("acme-web", "review", Set::Grant, C2, C1)
                .is_none()
        );
        // Only the admin's new yes does.
        records.add(grant(C1, &["view"])).unwrap();
        let yes = records.answer("acme-web", "review", Set::Grant, C2, C1);
        assert_eq!(words(yes), Some(vec!["view"]));
    }

    /// The push asks what the factory turns on: the newest on or off
    /// record answers, and no record means off.
    #[test]
    fn a_plugin_is_on_only_while_the_newest_on_or_off_record_says_so() {
        let mut records = Records::default();
        assert!(!records.is_on("acme-web", "review"));
        records
            .add(new(Kind::On, C1, &[], Who::Account(4_242)))
            .unwrap();
        assert!(records.is_on("acme-web", "review"));
        records
            .add(new(Kind::Off, C2, &[], Who::Account(4_242)))
            .unwrap();
        assert!(!records.is_on("acme-web", "review"));
        // A record for another pair moves nothing.
        records
            .add({
                let mut n = new(Kind::On, C1, &[], Who::Account(4_242));
                n.plugin = "floorplan".to_owned();
                n
            })
            .unwrap();
        assert!(!records.is_on("acme-web", "review"));
        assert!(records.is_on("acme-web", "floorplan"));
    }

    /// The state the push gets: the names it turns on, and the words and
    /// origins in force at each plugin's pin, never at another commit.
    #[test]
    fn the_plugin_state_holds_the_on_names_and_the_records_in_force_at_the_pins() {
        let mut records = Records::default();
        records.add(grant(C1, &["view"])).unwrap();
        let mut at_c2 = grant(C2, &["view", "menu"]);
        at_c2.plugin = "floorplan".to_owned();
        records.add(at_c2).unwrap();
        records.add(origin(C1, &["https://api.example"])).unwrap();
        records
            .add(new(Kind::On, C1, &[], Who::Account(4_242)))
            .unwrap();
        let pins: std::collections::BTreeMap<String, String> = [
            ("review".to_owned(), C1.to_owned()),
            ("floorplan".to_owned(), C2.to_owned()),
        ]
        .into_iter()
        .collect();
        let state = records.plugin_state("acme-web", &pins);
        let on: std::collections::BTreeSet<String> = ["review".to_owned()].into_iter().collect();
        assert_eq!(state.on, on);
        assert_eq!(state.grants.get("review"), Some(&vec!["view".to_owned()]));
        assert_eq!(
            state.grants.get("floorplan"),
            Some(&vec!["view".to_owned(), "menu".to_owned()])
        );
        assert_eq!(
            state.origins.get("review"),
            Some(&vec!["https://api.example".to_owned()])
        );
        // No origin record at C2: no entry, so no line (plugin spec v2, 5.1).
        assert!(!state.origins.contains_key("floorplan"));
    }

    /// The reader the push uses holds the move rule `answer` holds: a grant
    /// and an origin left at a commit the pin moved away from do not answer
    /// its return, and only a newer yes does (the probe of #1760's note).
    #[test]
    fn a_grant_at_a_moved_pin_is_not_in_force_for_the_push() {
        let mut records = Records::default();
        let given = records.add(grant(C1, &["view", "menu"])).unwrap();
        // The pin moves to C2, which asks less: the set is carried there.
        records.add(carry(C2, &["view"], given)).unwrap();
        let origins = records.add(origin(C1, &["https://a.example"])).unwrap();
        records
            .add(New {
                from: Some(origins),
                ..new(Kind::Carry, C2, &["https://a.example"], Who::Industry)
            })
            .unwrap();
        let pins: std::collections::BTreeMap<String, String> =
            [("review".to_owned(), C1.to_owned())].into_iter().collect();
        // The pin is back at C1. The old yes there is in force by the plain
        // rule, yet it is stale for the push, as it is for `answer`.
        let state = records.plugin_state("acme-web", &pins);
        assert!(!state.grants.contains_key("review"), "{state:?}");
        assert!(!state.origins.contains_key("review"), "{state:?}");
        // A pin that stays where the carry left it keeps its carried set.
        let at_c2: std::collections::BTreeMap<String, String> =
            [("review".to_owned(), C2.to_owned())].into_iter().collect();
        let state = records.plugin_state("acme-web", &at_c2);
        assert_eq!(state.grants.get("review"), Some(&vec!["view".to_owned()]));
        assert_eq!(
            state.origins.get("review"),
            Some(&vec!["https://a.example".to_owned()])
        );
        // The admin's new yes at the pin answers the return.
        records.add(grant(C1, &["view"])).unwrap();
        records.add(origin(C1, &["https://b.example"])).unwrap();
        let state = records.plugin_state("acme-web", &pins);
        assert_eq!(state.grants.get("review"), Some(&vec!["view".to_owned()]));
        assert_eq!(
            state.origins.get("review"),
            Some(&vec!["https://b.example".to_owned()])
        );
        // Once the return is answered at C1, the carried set at C2 is one
        // the pin moved away from in its turn: stale, as `answer` says.
        let state = records.plugin_state("acme-web", &at_c2);
        assert!(!state.grants.contains_key("review"), "{state:?}");
        assert!(!state.origins.contains_key("review"), "{state:?}");
        assert!(
            records
                .answer("acme-web", "review", Set::Grant, C1, C2)
                .is_none()
        );
    }

    /// The growth case: the pin moves to C2, which asks more, so no carry
    /// and the admin's new grant at C2 answers the move. When the pin then
    /// comes back to C1, the old grant there is stale for the push as it
    /// is for `answer`, until a newer yes answers the return.
    #[test]
    fn a_grant_left_behind_by_a_move_answered_by_a_fresh_grant_is_stale_for_the_push() {
        let mut records = Records::default();
        records.add(grant(C1, &["view", "menu"])).unwrap();
        records.add(grant(C2, &["view", "menu", "keep"])).unwrap();
        assert!(
            records
                .answer("acme-web", "review", Set::Grant, C1, C2)
                .is_some()
        );
        assert!(
            records
                .answer("acme-web", "review", Set::Grant, C2, C1)
                .is_none()
        );
        let pins: std::collections::BTreeMap<String, String> =
            [("review".to_owned(), C1.to_owned())].into_iter().collect();
        let state = records.plugin_state("acme-web", &pins);
        assert!(
            !state.grants.contains_key("review"),
            "stale grant yes for the push: {state:?}"
        );
        records.add(grant(C1, &["view"])).unwrap();
        let state = records.plugin_state("acme-web", &pins);
        assert_eq!(state.grants.get("review"), Some(&vec!["view".to_owned()]));
    }

    /// The same for origins: a fresh origin record at C2 answers the move,
    /// and the old origins at C1 are stale for the push when the pin comes
    /// back, until a newer yes answers the return.
    #[test]
    fn origins_left_behind_by_a_move_answered_by_fresh_origins_are_stale_for_the_push() {
        let mut records = Records::default();
        records.add(origin(C1, &["https://a.example"])).unwrap();
        records.add(origin(C2, &["https://b.example"])).unwrap();
        assert!(
            records
                .answer("acme-web", "review", Set::Origin, C2, C1)
                .is_none()
        );
        let pins: std::collections::BTreeMap<String, String> =
            [("review".to_owned(), C1.to_owned())].into_iter().collect();
        let state = records.plugin_state("acme-web", &pins);
        assert!(
            !state.origins.contains_key("review"),
            "stale origin yes for the push: {state:?}"
        );
        records.add(origin(C1, &["https://c.example"])).unwrap();
        let state = records.plugin_state("acme-web", &pins);
        assert_eq!(
            state.origins.get("review"),
            Some(&vec!["https://c.example".to_owned()])
        );
    }

    /// A word taken back while a move waits is written at both commits, the
    /// old one first, so the yes never brings it back when the lines move.
    #[test]
    fn a_word_taken_back_while_a_move_waits_stays_back() {
        let mut records = Records::default();
        records.add(grant(C1, &["view", "menu"])).unwrap();
        records.add(grant(C2, &["view", "menu", "keep"])).unwrap();
        records.add(grant(C1, &["view"])).unwrap();
        records.add(grant(C2, &["view", "keep"])).unwrap();
        let yes = records.answer("acme-web", "review", Set::Grant, C1, C2);
        assert_eq!(words(yes), Some(vec!["view", "keep"]));
        assert_eq!(force(&records, C1, Set::Grant), Some(vec!["view"]));
    }
}
