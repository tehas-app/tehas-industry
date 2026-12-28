//! `industry-millwright pseudonym`, for `scripts/pseudonym`: a stable
//! pseudonym for a real name (a product, an organisation, a host) in public
//! tickets, an adjective and an animal. The same name always gets the same
//! pseudonym, so tickets about one project stay linkable without naming it.
//!
//! The pick is a hash of the name keyed with a salt that never leaves this
//! machine, so nobody can find the name by hashing a list of candidates. The
//! table of names and pseudonyms is private too: it lives beside the memory.
//! The words, the hash and the numbering are the bash script's, so the
//! pseudonyms it gave stay the same. One word was replaced in its place in
//! 2.3.1: only a pick of that word is another, and a name in the table keeps
//! what it has.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub const USAGE: &str = "usage: pseudonym <name...> | list";

/// No name given.
pub const BAD_USAGE: u8 = 64;
/// The salt or the table could not be made.
pub const NOT_MADE: u8 = 78;

const ADJECTIVES: &[&str] = &[
    "able", "amber", "ample", "brave", "brisk", "bright", "calm", "cheery", "civil", "clever",
    "cosmic", "crisp", "curly", "daring", "dapper", "eager", "early", "easy", "fancy", "fleet",
    "fond", "frank", "gentle", "giddy", "glad", "grand", "happy", "hardy", "hearty", "humble",
    "jolly", "keen", "kind", "lively", "lucky", "lunar", "mellow", "merry", "mighty", "neat",
    "nimble", "noble", "perky", "plucky", "polite", "proud", "quick", "quiet", "rapid", "ready",
    "rosy", "rustic", "sassy", "shiny", "snappy", "steady", "sunny", "swift", "tidy", "upbeat",
    "vivid", "witty", "zesty",
];

const ANIMALS: &[&str] = &[
    "alpaca", "badger", "beaver", "bison", "bobcat", "camel", "cheetah", "condor", "coyote",
    "crane", "dingo", "dolphin", "donky", "eagle", "falcon", "ferret", "finch", "gecko", "gibbon",
    "gopher", "heron", "hippo", "ibex", "impala", "jackal", "kudu", "lemur", "lynx", "magpie",
    "marmot", "mink", "moose", "narwhal", "ocelot", "otter", "panda", "pika", "pelican", "penguin",
    "puffin", "quail", "rabbit", "raven", "seal", "shrew", "skunk", "sloth", "stork", "tapir",
    "tiger", "toucan", "turtle", "vole", "walrus", "weasel", "wombat", "yak", "zebra",
];

/// Where the table and the salt live.
pub struct Places {
    pub table: PathBuf,
    pub salt: PathBuf,
}

impl Places {
    /// `MW_PSEUDONYMS` for the table (default
    /// `~/.local/share/millwright/pseudonyms.tsv`), and
    /// `${MW_CONFIG_DIR:-~/.config/millwright}/pseudonym.salt`.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> Places {
        let set = |k: &str| var(k).filter(|v| !v.is_empty());
        let home = PathBuf::from(set("HOME").unwrap_or_default());
        let table = set("MW_PSEUDONYMS")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share/millwright/pseudonyms.tsv"));
        let config = set("MW_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config/millwright"));
        Places {
            table,
            salt: config.join("pseudonym.salt"),
        }
    }
}

/// One name, however it was written: lower case, each run of space one
/// space, none at the ends.
pub fn name(words: &[String]) -> String {
    let joined = words.join(" ").to_ascii_lowercase();
    joined
        .split([' ', '\t', '\n', '\x0b', '\x0c', '\r'])
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The adjective and animal `name` hashes to under `salt`.
pub fn pick(salt: &str, name: &str) -> String {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update([0]);
    h.update(name.as_bytes());
    let d = h.finalize();
    let word = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    format!(
        "{}-{}",
        ADJECTIVES[word(&d[0..4]) % ADJECTIVES.len()],
        ANIMALS[word(&d[4..8]) % ANIMALS.len()]
    )
}

/// The pseudonym a table row gives: the second field, or the whole line
/// when it has no tab, as `cut -f2` reads it.
fn held_by(line: &str) -> &str {
    match line.split_once('\t') {
        Some((_, rest)) => rest.split('\t').next().unwrap_or(""),
        None => line,
    }
}

/// The pseudonym for `name` given the table's text: the one it holds, or
/// a new pick, numbered when another name holds it, and whether it is new.
pub fn lookup(table: &str, salt: &str, name: &str) -> (String, bool) {
    if let Some(known) = table
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(n, _)| *n == name)
        .map(|(_, rest)| rest.split('\t').next().unwrap_or(""))
        .filter(|p| !p.is_empty())
    {
        return (known.to_owned(), false);
    }
    let pick = pick(salt, name);
    let taken = |p: &str| table.lines().any(|l| held_by(l) == p);
    let mut out = pick.clone();
    let mut n = 2;
    while taken(&out) {
        out = format!("{pick}-{n}");
        n += 1;
    }
    (out, true)
}

/// A private folder for `file`, as `umask 077` makes one.
fn make_dir(file: &Path) -> std::io::Result<()> {
    match file.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(d) => std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d),
        None => Ok(()),
    }
}

fn private() -> std::fs::OpenOptions {
    let mut o = std::fs::OpenOptions::new();
    o.mode(0o600);
    o
}

/// The salt, made on first use: 32 random bytes in hex.
fn salt(path: &Path) -> std::io::Result<String> {
    if let Ok(s) = std::fs::read_to_string(path)
        && !s.is_empty()
    {
        return Ok(s.trim_end_matches('\n').to_owned());
    }
    make_dir(path)?;
    let hex = settings::secrets::random_id().map_err(std::io::Error::other)?;
    private()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?
        .write_all(hex.as_bytes())?;
    Ok(hex)
}

/// `pseudonym <name...>` or `pseudonym list`. Returns the exit code: 0
/// printed; 64 no name given; 78 the salt or table cannot be made.
pub fn run(args: &[String], places: &Places) -> u8 {
    if args.is_empty() {
        eprintln!("{USAGE}");
        return BAD_USAGE;
    }
    if args[0] == "list" {
        if let Ok(text) = std::fs::read_to_string(&places.table) {
            print!("{text}");
        }
        return 0;
    }
    let name = name(args);
    if name.is_empty() {
        eprintln!("{USAGE}");
        return BAD_USAGE;
    }
    let salt = match salt(&places.salt) {
        Ok(s) => s,
        Err(_) => {
            eprintln!("pseudonym: could not make {}", places.salt.display());
            return NOT_MADE;
        }
    };
    let table = make_dir(&places.table).and_then(|()| {
        private().create(true).append(true).open(&places.table)?;
        std::fs::read_to_string(&places.table)
    });
    let Ok(table) = table else {
        eprintln!("pseudonym: could not make {}", places.table.display());
        return NOT_MADE;
    };
    let (pseudonym, new) = lookup(&table, &salt, &name);
    if new {
        let added = private()
            .append(true)
            .open(&places.table)
            .and_then(|mut f| f.write_all(format!("{name}\t{pseudonym}\n").as_bytes()));
        if added.is_err() {
            eprintln!("pseudonym: could not write {}", places.table.display());
            return NOT_MADE;
        }
    }
    println!("{pseudonym}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_word_lists_are_the_script_s() {
        assert_eq!(ADJECTIVES.len(), 63);
        assert_eq!(ANIMALS.len(), 58);
    }

    #[test]
    fn no_word_stands_twice_in_a_list() {
        for list in [ADJECTIVES, ANIMALS] {
            let once: std::collections::BTreeSet<_> = list.iter().collect();
            assert_eq!(once.len(), list.len());
        }
    }

    #[test]
    fn a_name_is_lower_case_and_single_spaced() {
        assert_eq!(name(&v(&["  Tehas", "\tLab \n"])), "tehas lab");
        assert_eq!(name(&v(&[" ", "\t"])), "");
    }

    #[test]
    fn the_picks_are_the_bash_script_s() {
        assert_eq!(pick(SALT, "tehas"), "mighty-tiger");
        assert_eq!(pick(SALT, "tehas lab"), "vivid-moose");
        assert_eq!(pick(SALT, "acme corp"), "eager-heron");
    }

    #[test]
    fn a_taken_pick_is_numbered() {
        assert_eq!(
            lookup("a\tmighty-tiger\nb\tmighty-tiger-2\n", SALT, "tehas"),
            ("mighty-tiger-3".into(), true)
        );
        assert_eq!(
            lookup("tehas\tcalm-otter\n", SALT, "tehas"),
            ("calm-otter".into(), false)
        );
        assert_eq!(
            lookup("mighty-tiger\n", SALT, "tehas"),
            ("mighty-tiger-2".into(), true),
            "a line with no tab holds itself, as cut -f2 reads it"
        );
    }
}
