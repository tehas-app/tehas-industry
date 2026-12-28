//! `industry-workshop read-keys`: one step in a folder with a reader's keys to
//! the factories, run by the host as the reader's own user. Programs of that
//! user can write in the folder, so nothing there is trusted: the folder and
//! each file are opened without following a link, and what is read is bounded.
//!
//! A key comes in by standard input and goes out by standard output, by `show`
//! alone. It is in no argument, no error and no log.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use factory_read::{Key, PlaceFault, Reader};

/// More bytes than a key's file has.
const KEY_MOST: u64 = 1 << 10;
/// The most bytes of the names that `list` prints.
const NAMES_MOST: usize = 64 << 10;
/// What the name of a staged file begins with. No key's file is named so.
const STAGED: &str = ".new-";
const MODE: u32 = 0o600;

fn failed(e: std::io::Error) -> PlaceFault {
    match e.kind() {
        ErrorKind::NotFound => PlaceFault::Missing,
        _ => PlaceFault::Failed,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// The names of the files that begin with `factory` and a dot, a line each,
    /// once what a cut `put` of that factory's staged is removed. The watch and
    /// the console have the keys to all factories in one folder, where the `put`
    /// of another may be at work.
    List {
        factory: String,
    },
    /// Every key's file of `factory` removed, whichever reader's, and what a cut
    /// `put` staged of them. One step, however many files somebody made.
    Clear {
        factory: String,
    },
    /// The factories that have a key's file in the folder, a line each.
    Factories,
    /// The key in `file`.
    Show {
        file: String,
    },
    /// Whether `file` holds the key that its name says.
    Holds {
        file: String,
    },
    /// The key of standard input put in `file`.
    Put {
        file: String,
    },
    Remove {
        file: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    folder: PathBuf,
    step: Step,
}

/// `<step> --folder DIR <name>`: a factory's for `list` and `clear`, none for
/// `factories`, else a key's file.
pub fn parse(rest: &[String]) -> Result<Args, String> {
    let (step, flag, folder, name) = match rest {
        [step, flag, folder, name] if step != "factories" => (step, flag, folder, name.as_str()),
        [step, flag, folder] if step == "factories" => (step, flag, folder, ""),
        _ => return Err("read-keys needs a step, --folder and a name".into()),
    };
    if flag != "--folder" || !Path::new(folder).is_absolute() {
        return Err("read-keys needs --folder and a whole path".into());
    }
    let file = || match Reader::of_key_file(name) {
        Some(_) => Ok(name.to_owned()),
        None => Err(format!("{name:?} is not the name of a key's file")),
    };
    let step = match step.as_str() {
        "list" if settings::is_name(name) => Step::List {
            factory: name.to_owned(),
        },
        "clear" if settings::is_name(name) => Step::Clear {
            factory: name.to_owned(),
        },
        "factories" => Step::Factories,
        "show" => Step::Show { file: file()? },
        "holds" => Step::Holds { file: file()? },
        "put" => Step::Put { file: file()? },
        "remove" => Step::Remove { file: file()? },
        _ => return Err("read-keys: no such step, or no factory's name".into()),
    };
    Ok(Args {
        folder: folder.into(),
        step,
    })
}

/// An open folder. A name in it is reached through its descriptor, so nobody
/// puts another folder in its place between two steps.
struct Folder(File);

impl Folder {
    fn open(at: &Path) -> Result<Folder, PlaceFault> {
        let folder = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(at)
            .map_err(failed)?;
        let about = folder.metadata().map_err(failed)?;
        match is_own(&about) && about.mode() & 0o077 == 0 {
            true => Ok(Folder(folder)),
            false => Err(PlaceFault::Open),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.path().join(name)
    }

    fn path(&self) -> PathBuf {
        format!("/proc/self/fd/{}", self.0.as_raw_fd()).into()
    }

    fn names(&self) -> Result<Vec<String>, PlaceFault> {
        let mut names = Vec::new();
        let mut long = 0;
        self.each(|name| {
            long += name.len() + 1;
            if long > NAMES_MOST {
                return Err(PlaceFault::Failed);
            }
            names.push(name);
            Ok(())
        })?;
        names.sort();
        Ok(names)
    }

    /// Gives `take` each name in the folder.
    fn each(
        &self,
        mut take: impl FnMut(String) -> Result<(), PlaceFault>,
    ) -> Result<(), PlaceFault> {
        for entry in fs::read_dir(self.path()).map_err(failed)? {
            // A name that is no text is no name of ours.
            if let Ok(name) = entry.map_err(failed)?.file_name().into_string() {
                take(name)?;
            }
        }
        Ok(())
    }

    /// Removes each of `factory`'s, however many there are. One that does not
    /// go holds up no other.
    fn clear(&self, factory: &str) -> Result<(), PlaceFault> {
        let staged = staged_of(factory);
        let mut gone = Ok(());
        self.each(|name| {
            if name.starts_with(&staged) || is_of(&name, factory) {
                gone = gone.and(remove(&self.at(&name)));
            }
            Ok(())
        })?;
        self.0.sync_all().map_err(failed).and(gone)
    }

    /// The key in `file`, which must be the one of its name.
    fn key(&self, file: &str) -> Result<Key, PlaceFault> {
        let opened = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.at(file));
        let opened = opened.map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP | libc::EACCES) => PlaceFault::Open,
            _ => failed(e),
        })?;
        let about = opened.metadata().map_err(failed)?;
        if !about.is_file() || !is_own(&about) || about.mode() & 0o7777 != MODE {
            return Err(PlaceFault::Open);
        }
        read_key(opened, file)
    }

    /// Whole or not at all. The file and then the folder are written to the disk
    /// by `sync` when this returns.
    fn put(
        &self,
        file: &str,
        key: &Key,
        mut sync: impl FnMut(&File) -> std::io::Result<()>,
    ) -> Result<(), PlaceFault> {
        let staged = self.at(&format!("{STAGED}{file}"));
        remove(&staged)?;
        let mut new = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(MODE)
            .open(&staged)
            .map_err(failed)?;
        new.write_all(key.secret().as_bytes()).map_err(failed)?;
        new.write_all(b"\n").map_err(failed)?;
        sync(&new).map_err(failed)?;
        fs::rename(&staged, self.at(file)).map_err(failed)?;
        sync(&self.0).map_err(failed)
    }
}

/// What the names of `factory`'s staged files begin with.
fn staged_of(factory: &str) -> String {
    format!("{STAGED}{factory}.")
}

/// Whether `name` is that of a file with a key to `factory`.
fn is_of(name: &str, factory: &str) -> bool {
    Reader::of_key_file(name).is_some_and(|(of, ..)| of == factory)
}

fn is_own(about: &fs::Metadata) -> bool {
    about.uid() == nix::unistd::geteuid().as_raw()
}

fn remove(at: &Path) -> Result<(), PlaceFault> {
    match fs::remove_file(at) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(e)),
        _ => Ok(()),
    }
}

fn read_key(from: impl Read, file: &str) -> Result<Key, PlaceFault> {
    let mut text = String::new();
    // No key is so long, so what is cut off here is none.
    let read = from.take(KEY_MOST).read_to_string(&mut text);
    read.map_err(|_| PlaceFault::Damaged)?;
    let key = Key::new(text.strip_suffix('\n').unwrap_or(&text));
    let (_, _, id) = Reader::of_key_file(file).ok_or(PlaceFault::Failed)?;
    key.filter(|key| key.id() == id.as_str())
        .ok_or(PlaceFault::Damaged)
}

fn lines<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|name| format!("{name}\n")).collect()
}

/// Does the step, with a key from `input`. Gives what is printed.
fn done(args: &Args, input: impl Read) -> Result<String, PlaceFault> {
    let folder = match (Folder::open(&args.folder), &args.step) {
        // Where there is no folder nothing is left in it.
        (Err(PlaceFault::Missing), Step::Clear { .. } | Step::Factories) => {
            return Ok(String::new());
        }
        (folder, _) => folder?,
    };
    match &args.step {
        Step::List { factory } => {
            let mut names = folder.names()?;
            let staged = staged_of(factory);
            for staged in names.iter().filter(|name| name.starts_with(&staged)) {
                remove(&folder.at(staged))?;
            }
            names.retain(|name| is_of(name, factory));
            Ok(lines(names.iter().map(String::as_str)))
        }
        Step::Clear { factory } => folder.clear(factory).map(|()| String::new()),
        Step::Factories => {
            let names = folder.names()?;
            let of = names.iter().filter_map(|name| Reader::of_key_file(name));
            Ok(lines(
                of.map(|(factory, ..)| factory).collect::<BTreeSet<_>>(),
            ))
        }
        Step::Show { file } => Ok(format!("{}\n", folder.key(file)?.secret())),
        Step::Holds { file } => folder.key(file).map(|_| String::new()),
        Step::Put { file } => {
            folder.put(file, &read_key(input, file)?, File::sync_all)?;
            Ok(String::new())
        }
        Step::Remove { file } => {
            remove(&folder.at(file))?;
            folder.0.sync_all().map_err(failed)?;
            Ok(String::new())
        }
    }
}

pub fn command(args: &Args) -> u8 {
    let printed = done(args, std::io::stdin().lock());
    let written = printed.and_then(|text| {
        let mut out = std::io::stdout().lock();
        out.write_all(text.as_bytes()).map_err(failed)?;
        out.flush().map_err(failed)
    });
    written.err().map_or(0, |fault| fault.exit())
}

#[cfg(test)]
mod tests;
