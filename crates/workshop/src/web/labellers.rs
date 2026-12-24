//! The pages of a factory without a chat. The workshop reaches no code host
//! for such a factory, so its pages follow the factory's own list of people:
//! they answer its allowed labellers, by the rule the presses follow
//! ([`TicketSetup::takes_from`]), and refuse everybody else.
//!
//! The list is `TEHAS_ALLOWED_LABELERS` of the factory's `instance.env`, read
//! from the workshop's clone of the settings every [`EVERY`]: a change counts
//! at the next read after the clone has pulled it, with no restart. A file
//! that names nobody answers nobody at once. One that does not read leaves
//! the last list for [`KEEP`] from its read, then answers nobody. The log
//! says once why. A factory that is given a chat is known by its repository
//! from the next start on, and its pages follow that.
//!
//! A list counts for [`KEEP`] and one more [`EVERY`] at the most, so the
//! pages do not stay open on a list that nothing reads any more.

use std::path::PathBuf;
use std::time::Duration;

use tokio::time::Instant;

use super::*;

/// How often the lists are read.
const EVERY: Duration = Duration::from_secs(60);
/// How long a list counts while its file does not read, from the start of
/// the last read that was good: as long as what is kept of a person.
const KEEP: Duration = Duration::from_secs(ticket_acts::KEEP.unsigned_abs());
/// What a person signed in who is not on the list reads.
pub const NOT_A_LABELLER: &str =
    "Only this factory's labellers may see its page here: ask one of them.";

/// A factory without a chat: its setup, whose `markers` each read fills, and
/// its `instance.env`.
pub struct Chatless {
    pub setup: TicketSetup,
    pub instance: PathBuf,
}

/// The list of a factory as last read, or why it answers nobody.
struct List {
    read: Instant,
    setup: Result<TicketSetup, String>,
}

/// The list of each factory without a chat.
#[derive(Default)]
pub(super) struct Kept(Mutex<BTreeMap<String, List>>);

impl App {
    /// Whether the pages of `f`, a factory without a chat, answer `login`.
    pub(super) fn shows_labeller(&self, f: &str, login: &str) -> bool {
        let kept = lock(&self.labellers.0);
        kept.get(f)
            .filter(|l| l.read.elapsed() < KEEP + EVERY)
            .and_then(|l| l.setup.as_ref().ok())
            .is_some_and(|setup| setup.takes_from(login))
    }

    /// Reads the labellers of each of `factories` once. The log says why a
    /// factory's page answers nobody, when that is news.
    pub fn read_labellers(&self, factories: &[Chatless]) {
        for c in factories {
            let (f, read) = (&c.setup.factory, Instant::now());
            let text = std::fs::read_to_string(&c.instance);
            let mut kept = lock(&self.labellers.0);
            let last = kept.get(f);
            let setup = match text {
                Ok(text) => {
                    let names = settings::instance_in_env(&text).labellers;
                    let mut setup = c.setup.clone();
                    setup.markers = names.into_iter().collect();
                    if setup.markers.is_empty() {
                        Err("TEHAS_ALLOWED_LABELERS names nobody".to_owned())
                    } else {
                        Ok(setup)
                    }
                }
                Err(_) if last.is_some_and(|l| l.setup.is_ok() && read - l.read < KEEP) => {
                    continue;
                }
                Err(e) => Err(e.to_string()),
            };
            let said = last.and_then(|l| l.setup.as_ref().err());
            if let Some(why) = setup.as_ref().err().filter(|why| said != Some(why)) {
                eprintln!(
                    "industry-workshop: {f}: its page answers nobody: factories/{f}/instance.env: {why}"
                );
            }
            kept.insert(f.clone(), List { read, setup });
        }
    }

    /// Reads them again every [`EVERY`], for as long as the workshop runs.
    pub async fn keep_labellers(self: Arc<Self>, factories: Vec<Chatless>) {
        loop {
            tokio::time::sleep(EVERY).await;
            self.read_labellers(&factories);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A workshop, the file of a factory without a chat and that factory.
    fn alone() -> (testing::TestDir, Arc<App>, PathBuf, Vec<Chatless>) {
        let d = testing::TestDir::new("workshop-labellers");
        let store = Arc::new(Store::open(&d.path().join("list.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        let file = d.path().join("instance.env");
        let setup = TicketSetup {
            factory: "acme-api".into(),
            repo: String::new(),
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        let all = vec![Chatless {
            setup,
            instance: file.clone(),
        }];
        (d, app, file, all)
    }

    fn write(file: &std::path::Path, names: &str) {
        let text = format!("TEHAS_REPO=acme/acme-api\nTEHAS_ALLOWED_LABELERS=\"{names}\"\n");
        std::fs::write(file, text).unwrap();
    }

    /// A list that is not read again counts for six minutes.
    #[tokio::test(start_paused = true)]
    async fn a_list_that_is_not_read_again_ends() {
        let (_d, app, file, all) = alone();
        write(&file, "mona");
        app.read_labellers(&all);
        tokio::time::sleep(Duration::from_secs(359)).await;
        assert!(app.shows_labeller("acme-api", "mona"), "at 359 s");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!app.shows_labeller("acme-api", "mona"), "at 360 s");
    }

    /// The list follows its file with no restart: a change counts within a
    /// minute, a file that names nobody answers nobody at once, and one that
    /// does not read leaves the last list for five minutes.
    #[tokio::test(start_paused = true)]
    async fn the_labellers_follow_the_file_of_the_settings() {
        let (_d, app, file, all) = alone();
        let names = |names: &str| write(&file, names);
        let shown = |login: &str| app.shows_labeller("acme-api", login);
        let secs = |n| tokio::time::sleep(Duration::from_secs(n));
        assert!(!shown("jules"), "not read yet");
        names("Jules mona");
        app.read_labellers(&all);
        tokio::spawn(Arc::clone(&app).keep_labellers(all));
        assert!(shown("jules") && shown("MONA") && !shown("jule") && !shown(""));
        assert!(!app.shows_labeller("acme-web", "jules"), "another factory");
        names("mona");
        secs(61).await;
        assert!(shown("mona") && !shown("jules"), "taken out");
        // Its last good read was at 60 s.
        std::fs::remove_file(&file).unwrap();
        secs(290).await;
        assert!(shown("mona"), "at 351 s");
        secs(10).await;
        assert!(!shown("mona"), "at 361 s");
        names("mona");
        secs(60).await;
        assert!(shown("mona"), "it reads again");
        names("");
        secs(60).await;
        assert!(!shown("mona"), "it names nobody");
    }
}
