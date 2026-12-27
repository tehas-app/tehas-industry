//! The reads the world's minor 3.1.0 added to resources 3.0.0 had: since
//! when a ticket is a part, the names of the labels, several work items of
//! one question, and what a handle's reads do not tell. The host's typed
//! view of the world leaves them out (`minor`), so each is called off the
//! instance by its name, past `Handle::exports`: a component that exports
//! none of it is sent nothing.

use tehas_ports::{At, BoardAsk, Bound, Got, LabelNames, PartSince, TicketKey, Untold, WorkItem};

use super::{
    as_key, as_number, at_most, by_number_key, cap, every, from, item_within, keys, past, reached,
    to, w, words, Entry, Fault, Given, Handle, PartFails, LATER,
};

pub(super) const PARTS_SINCE: &str = "[method]tickets.parts-since";
pub(super) const LABEL_NAMES: &str = "[method]tickets.label-names";
pub(super) const BLUEPRINTS_UNTOLD: &str = "[method]blueprints.untold";
pub(super) const CODE_HOST_UNTOLD: &str = "[method]code-host.untold";
pub(super) const WORK_ITEMS: &str = "[method]board.work-items";

pub(super) fn en_parts_since(keys_: &[TicketKey]) -> Entry {
    Entry::of(
        "tickets.parts_since",
        vec![("keys", keys_.iter().flat_map(as_key).collect())],
    )
}

pub(super) fn en_label_names(bound: Bound) -> Entry {
    Entry::of(
        "tickets.label_names",
        vec![("bound", as_number(bound.get()))],
    )
}

/// Several work items: their keys and the words of the ask. The number
/// words of each part ride beside them, as a batched read's do.
pub(super) fn en_work_items(keys_: &[TicketKey], ask: &BoardAsk) -> Entry {
    Entry::of(
        "board.work_items",
        vec![("keys", keys_.iter().flat_map(as_key).collect())],
    )
    .with(Some(words::keyed_ask(ask)))
}

/// One answer for each key, as the wire holds them.
type Each<W> = Vec<(w::TicketKey, Result<W, w::Outcome>)>;

impl<T: Given + Send + 'static> Handle<T> {
    /// A batched read of the export `name`, asked of keys: `more` gives
    /// what the call takes beside them, and `read` reads one key's answer.
    fn each_key<M, W, R>(
        &mut self,
        name: &'static str,
        entry: &Entry,
        keys_: &[TicketKey],
        call: impl Fn(Vec<w::TicketKey>) -> M,
        read: impl Fn(&TicketKey, W) -> Got<R>,
    ) -> Vec<(TicketKey, Got<R>)>
    where
        M: FnOnce(
                &mut wasmtime::Store<T>,
                &wasmtime::component::Instance,
                wasmtime::component::ResourceAny,
            ) -> wasmtime::Result<Each<W>>
            + 'static,
        W: 'static,
    {
        if let Err(o) = self.exports(name) {
            return every(keys_, o);
        }
        self.batched_export(
            entry,
            keys_,
            PartFails::OwnKeys,
            by_number_key,
            |part: &[TicketKey]| {
                let ask = call(keys(part));
                Box::new(move |_, i, s, h| ask(s, i, h).map(Ok))
            },
            |(k, answer)| {
                let key = from::ticket_key(k)?;
                let answer = answer.map_err(from::outcome);
                let answer = answer.and_then(|a| read(&key, a));
                Ok((key, answer))
            },
        )
        .unwrap_or_else(|o| every(keys_, o))
    }

    pub(super) fn parts_since(&mut self, keys_: &[TicketKey]) -> Vec<(TicketKey, Got<PartSince>)> {
        self.each_key(
            PARTS_SINCE,
            &en_parts_since(keys_),
            keys_,
            |asked| {
                move |s: &mut _, i: &_, h| -> wasmtime::Result<Each<w::PartSince>> {
                    reached(s, i, PARTS_SINCE, (h, asked))
                }
            },
            |_, p| from::part_since(p),
        )
    }

    /// The bound holds the labels left out too, counted before any name is
    /// read.
    pub(super) fn label_names(&mut self, bound: Bound) -> Got<LabelNames> {
        self.ask_export(
            self.until,
            Some(LABEL_NAMES),
            &en_label_names(bound),
            Box::new(move |_, i, s, h| reached(s, i, LABEL_NAMES, (h, bound.get()))),
            |l: w::LabelNames| {
                let left = l.left_out.iter().map(|l| l.count as usize);
                at_most(left.fold(l.names.len(), usize::saturating_add), bound.get())?;
                from::label_names(l)
            },
        )
    }

    /// Each item is held to the windows of the ask as `work-item`'s is, and
    /// its mentions, which this read does not tell, stand empty. An item of
    /// another ticket than its row names does not read.
    pub(super) fn work_items(
        &mut self,
        keys_: &[TicketKey],
        ask: &BoardAsk,
    ) -> Vec<(TicketKey, Got<WorkItem>)> {
        self.each_key(
            WORK_ITEMS,
            &en_work_items(keys_, ask),
            keys_,
            |asked| {
                let ask = to::board_ask(ask);
                move |s: &mut _, i: &_, h| -> wasmtime::Result<Each<w::WorkItem>> {
                    reached(s, i, WORK_ITEMS, (h, asked, ask))
                }
            },
            |key, i| {
                item_within(&i, ask)?;
                let mut item = of_its_key(key, from::work_item(i)?)?;
                item.ticket.mentioned_by.clear();
                Ok(item)
            },
        )
    }

    /// Holds the reads of a handle of the factory's own account to what the
    /// export `name` answers (`tells`). Another actor's caller reads it for
    /// itself.
    pub(super) fn names_untold(&mut self, name: &'static str) {
        self.untold = self.own.then_some(name);
    }

    /// Before a read of the factory's own handle: one that names anything
    /// it does not tell reads nothing, `refused` of `unsupported` with
    /// nothing sent, so no decision stands on a field that stands empty
    /// because it was not told. An answer that breaks its rule is `unread`
    /// of `malformed`, and reads nothing either. A board is held to the
    /// handles beside it.
    /// It is asked once, at the first read; a question that gave no answer
    /// is that read's own failure, counted on this handle, and is asked
    /// again. Answers the time the read itself ends by, which the two
    /// share.
    pub(super) fn tells(&self, until: Option<At>) -> Got<Option<At>> {
        let asked: Vec<(&Handle<T>, &'static str)> = std::iter::once(self)
            .chain(&self.beside)
            .filter_map(|h| Some((h, h.untold?)))
            .collect();
        if asked.is_empty() || self.whole.get() == Some(true) {
            return Ok(until);
        }
        if self.whole.get() == Some(false) {
            return Err(LATER);
        }
        let end = Some(cap(until));
        let mut whole = true;
        for (handle, name) in asked {
            let said = handle.ask_untold(end, name);
            let parts = said.map_err(|fault| self.failed_at(&fault))??;
            whole &= parts.is_none_or(|parts| parts.is_empty());
        }
        self.whole.set(Some(whole));
        past(end)?;
        if whole {
            Ok(end)
        } else {
            Err(LATER)
        }
    }

    /// What the reads of this handle do not tell, as the export `name`
    /// answers it, with no route to ask by: `unread` of `malformed` where
    /// it holds more rows than there are names, or one twice. None where
    /// the component has no such function.
    fn ask_untold(
        &self,
        until: Option<At>,
        name: &'static str,
    ) -> Result<Got<Option<Vec<Untold>>>, Fault> {
        if self.exports(name).is_err() {
            return Ok(Ok(None));
        }
        let parts = self.raw_export(
            until,
            None,
            Box::new(move |_, i, s, h| reached::<_, _, Vec<w::Untold>>(s, i, name, (h,)).map(Ok)),
        )?;
        let parts = parts.unwrap_or_else(|_: w::Outcome| vec![w::Untold::Unknown]);
        Ok(from::untold(parts).map(Some))
    }

    /// `untold` as the ports answer it. A component without the function
    /// is taken for one that does not say: all is untold, but on the
    /// factory's own handles, which such a component tells all. So is a
    /// call that gave no answer, or one that breaks its rule, on every
    /// handle.
    pub(super) fn untold_said(&self, name: &'static str) -> Vec<Untold> {
        match self.ask_untold(self.until, name) {
            Ok(Ok(Some(parts))) => parts,
            Ok(Ok(None)) if self.own => Vec::new(),
            Ok(Ok(None) | Err(_)) => Untold::unsaid(),
            Err(fault) => {
                self.failed_at(&fault);
                Untold::unsaid()
            }
        }
    }
}

/// `item`, the answer for `key`, where it is that ticket's.
pub(super) fn of_its_key(key: &TicketKey, item: WorkItem) -> Got<WorkItem> {
    match item.ticket.digest.key == *key {
        true => Ok(item),
        false => Err(from::MALFORMED),
    }
}

/// Whether every key was refused as unsupported: the component does not
/// export the read, or does not serve this ask of it.
pub(super) fn unserved<R>(answers: &[(TicketKey, Got<R>)]) -> bool {
    let refused = |a: &Got<R>| matches!(a, Err(o) if *o == LATER);
    !answers.is_empty() && answers.iter().all(|(_, a)| refused(a))
}
