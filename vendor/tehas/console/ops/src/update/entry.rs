//! The fetch rule of `tehas update`: the entry packages of the release's
//! own default entries (`crate::plugin::RELEASE_DEFAULTS`), fetched over
//! https with no credential and checked before anything stops or starts.
//!
//! `prepare` calls [`holds`] under the update lock, before the code moves
//! and before install.sh runs: the update has stopped or restarted nothing
//! of the host at that point, so a package that is not the one its entry
//! names refuses the run while the host still runs as it did. Each package
//! is read on the anonymous handle of its own entry's repository, never on
//! the factory's account, and staged in a place of the update's own beside
//! the release download (`<home>/tmp`). There the host's own tar lists it,
//! and the check reads the files under `dist/` out of it — never its raw
//! bytes — within the bounds vetting reads files at: plain files only, no
//! links or hard links, no absolute or parent paths, nothing outside
//! `dist/` but the two plain marks every published plugin package carries
//! at its root (`tehas-package.sha256` and `tehas-plugin.json`, admitted
//! by those names, held to the read bound of their kinds and read out
//! never), each file within the read bound of its kind and the whole dist
//! within a bound of its own. Those files are hashed by the core's
//! own rule, the listing digest the entry's dist hash is drawn from, and
//! must be the files the entry names. A package that disagrees, one the
//! unpack refuses, or one that cannot be fetched ends the run with a named
//! reason naming the package. With the plugins feature off the update asks
//! the entries' repositories nothing.

use super::release::Releases;
use super::{say, tell, temp_dir, Host};
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;
use tehas_core::plugin::exec::{Cmd, Exec};
use tehas_ports::{Actor, FileName, TagName};

/// The bound of one entry package read. The published packages are a few
/// megabytes at most, and the read shares the update's own download bound
/// (the release download's 600 seconds).
const PACKAGE_LIMIT: u64 = 600;
/// The most bytes one entry package may hold: far above any published
/// package, so a larger answer is refused before it is written.
const PACKAGE_MAX: u64 = 1 << 26;
/// The most files the check counts under `dist/`: far above any published
/// package's dist, so a package listing more is refused as a flood rather
/// than unpacked.
const DIST_FILES_MAX: usize = 1024;
/// The two plain files every real plugin package carries at its root
/// beside its dist: the plugin's manifest and the package's own list of
/// digests. The check admits them by these names and no other, holds each
/// to the read bound of its kind, and reads neither out: the dist alone
/// is what the entry's number names.
const ROOT_FILES: [&str; 2] = ["tehas-package.sha256", "tehas-plugin.json"];
/// The most bytes the unpack will read out of one package in all: a few
/// times the fetch's own bound, held over the whole dist and not only the
/// file at hand, so no listing's sizes nor a member's answer can lead the
/// check past it.
const TOTAL_UNPACKED_MAX: u64 = 4 * PACKAGE_MAX;

/// The published package of an entry: the release asset of the entry's own
/// version, named as the plugin's releases name their packages:
/// `<plugin>-<tag>.plugin.tgz` at the tag `v<version>` of the entry.
pub fn package_of(plugin: &str, version: &str) -> (String, String) {
    let tag = format!("v{version}");
    (tag.clone(), format!("{plugin}-{tag}.plugin.tgz"))
}

/// Whether the plugin world stands on this host: the entry packages belong
/// to it, and with the feature off the update asks their repositories
/// nothing, as the plugins' step of the run does.
fn plugins_on() -> bool {
    tehas_core::features::on_in("plugins", &|name| env::var(name).unwrap_or_default())
}

/// The entry packages of the release's own default entries: each fetched
/// anonymously into a staging place of the update's own under `<home>/tmp`,
/// unpacked under the bounds below, and its dist files checked against the
/// entry's own dist hash. Ok when every package is the one its entry
/// names; the named reasons of the first that is not. The staging place is
/// removed whether the package stands or not.
pub(crate) fn holds(defaults: &str, host: &Host, site: Releases) -> Result<(), Vec<String>> {
    if !plugins_on() {
        return Ok(());
    }
    let entries = match tehas_core::plugin::vetted::parse_defaults(defaults.as_bytes()) {
        Ok(d) => d.entries,
        Err(why) => {
            return Err(vec![format!(
                "update: the release's default entries are refused, so the entry packages cannot be checked: {why}"
            )])
        }
    };
    let tmp = host.home.join("tmp");
    let _ = fs::create_dir_all(&tmp);
    // The host's own tar, through the same seam the plugin reviews read
    // their tarballs with: the check reads the staged package only as the
    // host's tar lets it.
    let mut run = tehas_core::plugin::exec::Host;
    for d in &entries {
        let (tag, package) = package_of(&d.plugin, &d.entry.version);
        let stage = match temp_dir(&tmp, "entry.") {
            Ok(dir) => dir,
            Err(_) => {
                return Err(vec![format!(
                    "update: could not make a place to stage the entry package {package}: nothing was changed"
                )])
            }
        };
        // The fetch, the unpack and the hash answer together: whatever the
        // fetch could not bring, whatever the package is not, or whatever
        // its dist files are not, the staging place goes away with the
        // reason.
        let got = fetch(site, &d.entry.repo, &tag, &package, &stage)
            .and_then(|()| stands(&stage, &package, &d.entry.dist_sha256, &mut run));
        let _ = fs::remove_dir_all(&stage);
        got?;
        say(&format!(
            "update: the entry package {package} of {} is fetched and its hash is the entry's",
            d.entry.repo
        ));
    }
    Ok(())
}

/// The package of the entry's own repository and version, read on the
/// anonymous handle: the entry packages are public, and the update carries
/// no credential for them. A repository that answers 401 to the anonymous
/// read is refused with its reason, never retried with a token.
fn fetch(
    site: Releases,
    repo: &str,
    tag: &str,
    package: &str,
    into: &Path,
) -> Result<(), Vec<String>> {
    let refused = |why: String| {
        vec![format!(
            "update: could not fetch the entry package {package} of {repo}: {why}; nothing was changed"
        )]
    };
    let at = TagName::new(tag).map_err(|_| refused("not a tag".to_string()))?;
    let file = FileName::new(package).map_err(|_| refused("not a file name".to_string()))?;
    let mut handle = site(&Actor::Anonymous, repo, Duration::from_secs(PACKAGE_LIMIT))
        .map_err(|why| refused(why.line().to_string()))?;
    let mut out = match fs::File::create(into.join(package)) {
        Ok(f) => f,
        Err(_) => return Err(refused("could not write it here".to_string())),
    };
    handle
        .download(&at, &file, PACKAGE_MAX, &mut out)
        .map_err(|why| refused(why.line().to_string()))
}

/// The files under `dist/` of the staged package, read whole through the
/// host's own tar: the listing is taken first, and the package is refused
/// before a single byte of it is read out if it holds a link or a hard
/// link, a member that is not a plain file or a place, a name without a
/// path, a name absolute or climbing through a parent step, a file past
/// the read bound of its kind, more bytes under dist than the whole allows
/// together, more files than the check counts, or no file under `dist/` at
/// all. Nothing outside `dist/` is ever written or hashed: the two plain
/// files a real package carries at its root, [`ROOT_FILES`], stand
/// admitted by name within their read bounds and are read out never; any
/// other member outside the dist place, and either root name standing as
/// a link or a place, refuses the whole package.
fn unpack(
    dir: &Path,
    package: &str,
    run: &mut dyn Exec,
) -> Result<Vec<(String, Vec<u8>)>, Vec<String>> {
    let refused = |why: String| {
        vec![format!(
            "update: could not unpack the entry package {package}: {why}; nothing was changed"
        )]
    };
    let staged = dir.join(package);
    let listing = run.run(&Cmd::new(
        "timeout",
        vec![
            "60".into(),
            "tar".into(),
            "-tzvf".into(),
            staged.display().to_string(),
        ],
    ));
    if !listing.ok {
        return Err(refused(format!(
            "the host's tar cannot read it as a package: {}",
            listing.without_command().told()
        )));
    }
    let mut names: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    for (nth, line) in String::from_utf8_lossy(&listing.out).lines().enumerate() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // `perms owner/group size date time name`, a link adding
        // `-> target` and a hard link `link to <name>`: at least six
        // fields stand before a listing names anything.
        if fields.len() < 6 {
            return Err(refused(format!(
                "entry {} of its listing names no path",
                nth + 1
            )));
        }
        let kind = fields[0].chars().next().unwrap_or_default();
        // Vetting admits no spaces into a dist file name, so the words a
        // link or hard link adds are never part of a member's name.
        let name = fields[5..]
            .iter()
            .copied()
            .take_while(|f| *f != "->" && *f != "link" && *f != "to")
            .collect::<Vec<_>>()
            .join(" ");
        if kind == 'l' {
            return Err(refused(format!("the package holds the link {name}")));
        }
        if kind == 'h' {
            return Err(refused(format!("the package holds the hard link {name}")));
        }
        if kind != '-' && kind != 'd' {
            return Err(refused(format!(
                "the package holds {name}, which is not a plain file"
            )));
        }
        if name.is_empty() || name == "." {
            return Err(refused(format!(
                "entry {} of its listing names no path",
                nth + 1
            )));
        }
        let climbs = name.starts_with('/') || name.split('/').any(|part| part == "..");
        // The two marks a real package carries at its root are admitted by
        // these names and no other; nothing else stands outside the dist.
        let root = ROOT_FILES.contains(&name.as_str());
        if climbs || !(root || name == "dist" || name == "dist/" || name.starts_with("dist/")) {
            return Err(refused(format!(
                "the package holds {name}, a file outside the dist place"
            )));
        }
        if kind == 'd' {
            if root {
                return Err(refused(format!(
                    "the package holds {name} as a place, where a real package keeps a plain file"
                )));
            }
            continue;
        }
        let size = fields[2].parse::<u64>().map_err(|_| {
            refused(format!(
                "the listing sizes {name} in no number the check reads"
            ))
        })?;
        let bound = tehas_core::plugin::dist::read_max(&name);
        if size > bound {
            return Err(refused(format!(
                "the package holds {name} at {size} bytes, over the read bound {bound} of its kind"
            )));
        }
        if root {
            // Seen, sized within the bound of its kind, and left in the
            // package: the check reads out and hashes the dist alone, so
            // the entry's number keeps naming the dist files only.
            continue;
        }
        total = total.saturating_add(size);
        if total > TOTAL_UNPACKED_MAX {
            return Err(refused(format!(
                "the package holds more than {TOTAL_UNPACKED_MAX} bytes under dist"
            )));
        }
        if names.len() + 1 > DIST_FILES_MAX {
            return Err(refused(format!(
                "the package holds more than {DIST_FILES_MAX} files under dist"
            )));
        }
        names.push(name);
    }
    if names.is_empty() {
        return Err(refused(
            "no file under dist stands in the package".to_string(),
        ));
    }
    // Each accepted file is read out whole, and the bounds hold over the
    // reading too: what the listing promised is what the answer may be.
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut come: u64 = 0;
    for name in &names {
        let read = run.run(&Cmd::new(
            "timeout",
            vec![
                "60".into(),
                "tar".into(),
                "-xzOf".into(),
                staged.display().to_string(),
                name.clone(),
            ],
        ));
        if !read.ok {
            return Err(refused(format!(
                "the file {name} could not be read out of it: {}",
                read.without_command().told()
            )));
        }
        let bound = tehas_core::plugin::dist::read_max(name);
        if read.out.len() as u64 > bound {
            return Err(refused(format!(
                "the file {name} came out at {} bytes, over the read bound {bound} of its kind",
                read.out.len()
            )));
        }
        come = come.saturating_add(read.out.len() as u64);
        if come > TOTAL_UNPACKED_MAX {
            return Err(refused(format!(
                "the package gave out more than {TOTAL_UNPACKED_MAX} bytes under dist"
            )));
        }
        files.push((name.clone(), read.out));
    }
    Ok(files)
}

/// The unpacked dist files against the entry's own dist hash: the listing
/// digest the producer drew from these very files, never the hash of the
/// package's raw bytes. The two must agree before anything of the host
/// moves.
fn lists_to(files: &[(String, Vec<u8>)], package: &str, want: &str) -> Result<(), Vec<String>> {
    let got = tehas_core::plugin::dist::sha256(files);
    if got != want {
        return Err(vec![format!(
            "update: the entry package {package} is refused: its sha256 {got} does not match the entry's {want}; nothing was changed"
        )]);
    }
    Ok(())
}

/// Whether the package staged in `dir` is the one an entry of the dist hash
/// `want` names: unpacked under the bounds of [`unpack`], its files under
/// `dist/` listed to the hash. The update holds a fetched package to this,
/// and `xtask adapter-component` the release's own before it is cut.
pub fn stands(
    dir: &Path,
    package: &str,
    want: &str,
    run: &mut dyn Exec,
) -> Result<(), Vec<String>> {
    unpack(dir, package, run).and_then(|files| lists_to(&files, package, want))
}

/// What `prepare` does with the entry packages: the named reasons of a
/// package that is not the one its entry names, said here so the run ends
/// red before its code moves.
pub(crate) fn check(host: &Host, site: Releases) -> Result<(), u8> {
    match holds(crate::plugin::RELEASE_DEFAULTS, host, site) {
        Ok(()) => Ok(()),
        Err(whys) => {
            whys.iter().for_each(|why| tell(why));
            Err(1)
        }
    }
}

#[cfg(test)]
mod tests {
    //! The fetch rule, on the update runner. Each law runs `prepare` (or
    //! [`holds`] itself) in a child of this test binary whose PATH carries
    //! recording stubs of the programs that stop and start, and whose
    //! settings name one host: the child prints every handle the fetch
    //! asked for and every package read it served, with the number of
    //! stop-or-start children the stubs had recorded at each fetch. No law
    //! reaches the network: the entries' repository answers from these
    //! bytes, and the release's list comes from the ports' fake.
    use super::*;
    use crate::update::testing::dir;
    use crate::update::{Asked, Mode, Prepared};
    use std::num::NonZeroU32;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use tehas_core::testing::{write_exe, DOCKER_BIN, SYSTEMCTL_BIN};
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::*;

    /// The one file a published package stands on, and the bytes answering
    /// in its place. The laws pack these into real packages and hash them
    /// at run time through the producer's own rule, so no long hexadecimal
    /// word stands in this file.
    const DIST_FILE: &str = "dist/wasm/adapter.wasm";
    const WASM_BYTES: &[u8] = b"the plugin's own wasm\n";
    const TAMPERED_BYTES: &[u8] = b"wasm answering for another\n";
    /// A file no package carries beside its dist: outside the dist place
    /// and named by nothing the check admits, it refuses the whole
    /// package. The two files a real package does carry at its root, the
    /// manifest and the list of digests named by [`ROOT_FILES`], are plain
    /// files admitted by name.
    const SIDE_FILE: &str = "README.md";
    const SIDE_BYTES: &[u8] = b"a readme beside the dist\n";
    /// The manifest a published package carries at its root.
    const MANIFEST_BYTES: &[u8] = b"{\"plugin\":\"github\"}\n";

    /// The files of a package the entry names: the one dist file, whole.
    fn named_files() -> Vec<(String, Vec<u8>)> {
        vec![(DIST_FILE.to_string(), WASM_BYTES.to_vec())]
    }

    /// The files of a package answering for another: the same name, other
    /// bytes under it.
    fn tampered_files() -> Vec<(String, Vec<u8>)> {
        vec![(DIST_FILE.to_string(), TAMPERED_BYTES.to_vec())]
    }

    /// A listing's own line is another program's word: a refusal says which one it was.
    #[test]
    fn an_entry_that_names_no_path_is_told_by_its_number() {
        use tehas_core::plugin::exec::fake::{ok, Fake};
        let good = "drwxr-xr-x a/b 0 2026-10-01 00:00 dist/";
        for line in [
            "madeUp01 of five words only",
            "-rw-r--r-- a/b 0 2026-10-01 00:00 -> madeUp01",
        ] {
            let mut run = Fake::new();
            run.on("-tzvf", ok(&format!("{good}\n{line}\n")));
            let why = unpack(Path::new("/nonexistent"), "a.tgz", &mut run).unwrap_err();
            assert_eq!(why.len(), 1, "{why:?}");
            assert!(
                why[0].contains("entry 2 of its listing names no path"),
                "{why:?}"
            );
            assert!(!why[0].contains("madeUp01"), "{why:?}");
        }
    }

    /// A place of the laws' own to pack in, cut by the process id and a
    /// word, so laws running side by side never share a name.
    fn work_place(word: &str) -> PathBuf {
        let work = std::env::temp_dir().join(format!("entry-pack-{}-{word}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(work.join("tree")).expect("the packing place is there");
        work
    }

    /// Pack named places of the work's tree into a real published package:
    /// the bytes of a tar.gz made by the same tar the host's check reads
    /// with. `extra` carries any option the law's shape needs of tar
    /// itself, put before the member names.
    fn pack(work: PathBuf, members: &[String], extra: &[String]) -> Vec<u8> {
        let tgz = work.join("package.tgz");
        let mut args: Vec<String> = vec![
            "-czf".into(),
            tgz.display().to_string(),
            "-C".into(),
            work.join("tree").display().to_string(),
        ];
        args.extend(extra.iter().cloned());
        args.extend(members.iter().cloned());
        let made = Command::new("tar")
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .expect("tar runs");
        assert!(
            made.status.success(),
            "the package packs: {}",
            String::from_utf8_lossy(&made.stderr)
        );
        let bytes = fs::read(&tgz).expect("the packed package stands");
        let _ = fs::remove_dir_all(&work);
        bytes
    }

    /// Pack files into a real published package: the bytes of a tar.gz
    /// whose members stand at the names given, each top-level place of
    /// them a member of the archive as a published package's tree is.
    fn a_package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let work = work_place("pack");
        let mut members: Vec<String> = Vec::new();
        for (name, bytes) in files {
            let to = work.join("tree").join(name);
            fs::create_dir_all(to.parent().expect("every file packs under a place"))
                .expect("the file's place is there");
            fs::write(&to, bytes).expect("the file stands to pack");
            let top = name
                .split('/')
                .next()
                .expect("every file has a name")
                .to_string();
            if !members.contains(&top) {
                members.push(top);
            }
        }
        pack(work, &members, &[])
    }

    /// A package with an empty dist place and nothing else: every rule of
    /// the unpack passes it, and it is the hash's own leg that has no file
    /// under dist to name.
    fn a_package_without_dist() -> Vec<u8> {
        let work = work_place("nodist");
        fs::create_dir_all(work.join("tree").join("dist")).expect("the empty dist place is there");
        pack(work, &["dist".to_string()], &[])
    }

    /// The named package with a readme standing beside the dist tree: a
    /// plain file outside dist, which the unpack lets stand nowhere.
    fn a_package_beyond_dist() -> Vec<u8> {
        a_package(&[(DIST_FILE, WASM_BYTES), (SIDE_FILE, SIDE_BYTES)])
    }

    /// The named package as the plugin's releases really publish it: the
    /// one dist file, whole, beside the two plain files every package
    /// carries at its root, the list of digests and the manifest.
    fn a_package_as_published() -> Vec<u8> {
        a_package(&[
            (DIST_FILE, WASM_BYTES),
            ("tehas-package.sha256", &an_index()),
            ("tehas-plugin.json", MANIFEST_BYTES),
        ])
    }

    /// The index a published package carries at its root: a line for each of
    /// its files, the manifest among them.
    fn an_index() -> Vec<u8> {
        [
            (DIST_FILE, WASM_BYTES),
            ("tehas-plugin.json", MANIFEST_BYTES),
        ]
        .iter()
        .map(|(name, bytes)| format!("{}  {name}\n", tehas_core::sum::sha256_hex(bytes)))
        .collect::<String>()
        .into_bytes()
    }

    /// The named package with a link standing in its dist: a member that
    /// answers for a file of another kind, which the unpack reads never.
    fn a_package_with_a_link() -> Vec<u8> {
        let work = work_place("link");
        let dist = work.join("tree").join("dist");
        fs::create_dir_all(dist.join("wasm")).expect("the dist place is there");
        fs::write(dist.join("wasm").join("adapter.wasm"), WASM_BYTES)
            .expect("the file stands to pack");
        symlink("/etc/passwd", dist.join("escape")).expect("the link stands to pack");
        pack(work, &["dist".to_string()], &[])
    }

    /// The named package with its file's name climbing out of the dist
    /// place: GNU tar stores a member's internal parent step as written,
    /// so the listing itself carries the climb.
    fn a_package_with_a_parent_step() -> Vec<u8> {
        let work = work_place("parent");
        let dist = work.join("tree").join("dist");
        fs::create_dir_all(dist.join("wasm")).expect("the dist place is there");
        fs::write(dist.join("wasm").join("adapter.wasm"), WASM_BYTES)
            .expect("the file stands to pack");
        pack(
            work,
            &["dist".to_string()],
            &["-P".into(), "--transform=s|wasm|../escape|".into()],
        )
    }

    /// The named shape with the dist file grown past the read bound of its
    /// kind: the listing names the size before any byte is read out.
    fn a_package_over_its_bound() -> Vec<u8> {
        let big = vec![b'x'; tehas_core::plugin::dist::read_max(DIST_FILE) as usize + 1];
        a_package(&[(DIST_FILE, &big)])
    }

    /// The named shape with one file under dist more than the check counts:
    /// a flood is refused as a flood, never unpacked.
    fn a_package_of_too_many_files() -> Vec<u8> {
        let files: Vec<(String, Vec<u8>)> = (0..=super::DIST_FILES_MAX)
            .map(|i| (format!("dist/f-{i:05}.txt"), b"one line\n".to_vec()))
            .collect();
        let named: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        a_package(&named)
    }

    /// The named package with a hard link standing in its dist: the same
    /// bytes answering twice, which no listing of a dist may count as two
    /// files, and which the unpack reads never.
    fn a_package_with_a_hard_link() -> Vec<u8> {
        let work = work_place("hard");
        let dist = work.join("tree").join("dist");
        fs::create_dir_all(dist.join("wasm")).expect("the dist place is there");
        let file = dist.join("wasm").join("adapter.wasm");
        fs::write(&file, WASM_BYTES).expect("the file stands to pack");
        fs::hard_link(&file, dist.join("side.bin")).expect("the hard link stands to pack");
        pack(work, &["dist".to_string()], &[])
    }

    /// The named shape grown into a bomb: members each whole within the
    /// bound of its kind, together past the bound of the whole dist. The
    /// listing carries their sizes, so the unpack is refused before one of
    /// them is read out.
    fn a_package_of_too_many_bytes() -> Vec<u8> {
        let each = tehas_core::plugin::dist::read_max("dist/pad.bin") as usize;
        let count = (super::TOTAL_UNPACKED_MAX / each as u64 + 1) as usize;
        let pad = vec![b'0'; each];
        let files: Vec<(String, Vec<u8>)> = (0..count)
            .map(|i| (format!("dist/pad-{i:02}.bin"), pad.clone()))
            .collect();
        let named: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        a_package(&named)
    }

    /// The fixture entry's repository, plugin and version.
    const FIX_REPO: &str = "o/plugin";
    const FIX_PLUGIN: &str = "github";
    const FIX_VERSION: &str = "1.2.3";
    /// The tag and published name of the fixture package.
    const FIX_TAG: &str = "v1.2.3";
    const FIX_PACKAGE: &str = "github-v1.2.3.plugin.tgz";
    /// The newest release of the factory's own repository in the fake.
    const TEHAS_TAG: &str = "v1.0.0";

    /// The release's own entry, read from the shipped file at run time:
    /// its repository, the tag of its own version, the package that tag
    /// names, and the dist hash it binds. The laws of the real path read
    /// these instead of naming them here.
    fn release_entry() -> (String, String, String, String) {
        let d =
            tehas_core::plugin::vetted::parse_defaults(crate::plugin::RELEASE_DEFAULTS.as_bytes())
                .expect("the release's own default entries parse");
        let d = d.entries.first().expect("the release names one entry");
        let (tag, package) = package_of(&d.plugin, &d.entry.version);
        (
            d.entry.repo.clone(),
            tag,
            package,
            d.entry.dist_sha256.clone(),
        )
    }

    /// The default entries of one fixture entry, its dist hash naming
    /// `dist`.
    fn defaults_of(repo: &str, plugin: &str, version: &str, dist: &str) -> String {
        serde_json::json!({
            "api": 1,
            "entries": [{
                "plugin": plugin,
                "list_serial": 1,
                "entry": {
                    "repo": repo,
                    "commit": "c".repeat(40),
                    "version": version,
                    "dist_sha256": dist,
                    "manifest_sha256": "a".repeat(64),
                    "routes_sha256": null,
                    "vendor": {},
                    "wasm": {},
                    "origins": null,
                    "grants": [],
                    "policy": format!("{}@2.0.0", concat!("tehas", ":plugin")),
                    "tests": "passed",
                    "blessed": false,
                    "state": "vetted",
                    "at": "2026-12-01T00:00:00Z",
                    "by": "vet.yml",
                    "refusal": null
                }
            }]
        })
        .to_string()
    }

    /// One package read the fixture served: its repository, tag and file
    /// name, and how many stop-or-start children the stubs had recorded
    /// when it answered.
    type FetchRecord = (String, String, String, usize);
    /// The record of every package read, shared with the handles.
    type Fetches = Arc<Mutex<Vec<FetchRecord>>>;

    /// Whether a handle was made with no credential.
    fn who(by: &Actor) -> String {
        if *by == Actor::Anonymous {
            "anonymous".to_string()
        } else {
            format!("named {by:?}")
        }
    }

    fn unsupported() -> Outcome {
        Outcome::Refused(Refusal::Unsupported)
    }

    /// The fixture's answers: the bytes of the entry's repository, the
    /// outcome that answer stands in for when the law says the read fails,
    /// the fake's list of the factory's own releases, and the record of
    /// every handle made and every package read asked for, each fetch
    /// keeping how many stop-or-start children the stubs had recorded when
    /// it answered.
    #[derive(Clone)]
    struct Fixture {
        entry_repo: String,
        served: Arc<Vec<u8>>,
        fail: Arc<Option<Outcome>>,
        asked: Arc<Mutex<Vec<(String, String)>>>,
        fetched: Fetches,
        stublog: PathBuf,
        world: World,
    }

    impl Fixture {
        fn stub_lines(&self) -> usize {
            fs::read_to_string(&self.stublog).map_or(0, |t| t.lines().count())
        }

        /// The handle maker the update is given: the entry's repository
        /// answers from the fixture, every other repository — the
        /// factory's own — from the ports' fake. Each handle made is
        /// recorded with the actor that asked for it.
        fn site(&self) -> impl Fn(&Actor, &str, Duration) -> Got<Box<dyn CodeHost + Send>> + '_ {
            move |by, repo, _bound| {
                self.asked.lock().unwrap().push((who(by), repo.to_string()));
                if repo == self.entry_repo {
                    Ok(Box::new(FixtureHost {
                        fixture: self.clone(),
                        repo: repo.to_string(),
                    }))
                } else {
                    FakeSite::new(&self.world).code_host(by, Caller::new("update"))
                }
            }
        }
    }

    /// The entry's repository, answered from the fixture: only the package
    /// read stands; everything else is refused here, as nothing of the
    /// update asks this repository anything else.
    struct FixtureHost {
        fixture: Fixture,
        repo: String,
    }

    impl Reports for FixtureHost {
        fn take_reports(&mut self) -> Got<Vec<Report>> {
            Ok(Vec::new())
        }
    }

    impl Cites for FixtureHost {
        fn cite(&self, _: &Cite) -> String {
            String::new()
        }
        fn link(&self, _: &Cite) -> Option<WebLink> {
            None
        }
    }

    impl CodeHost for FixtureHost {
        fn download(
            &mut self,
            tag: &TagName,
            file: &FileName,
            _limit: u64,
            into: &mut dyn std::io::Write,
        ) -> Did {
            self.fixture.fetched.lock().unwrap().push((
                self.repo.clone(),
                tag.as_str().to_string(),
                file.as_str().to_string(),
                self.fixture.stub_lines(),
            ));
            match self.fixture.fail.as_ref() {
                Some(why) => Err(why.clone()),
                None => into
                    .write_all(&self.fixture.served)
                    .map_err(|_| unsupported()),
            }
        }
        fn facts(&mut self) -> Got<Facts> {
            Err(unsupported())
        }
        fn branch(&mut self, _: &Branch) -> Got<Option<CommitId>> {
            Err(unsupported())
        }
        fn file(&mut self, _: &RepoPath, _: &Rev, _: u64) -> Got<Vec<u8>> {
            Err(unsupported())
        }
        fn changes(&mut self, _: &ChangeFilter, _: Bound) -> Got<Whole<ChangeDigest>> {
            Err(unsupported())
        }
        fn change(&mut self, _: ChangeNo, _: Bound) -> Got<Change> {
            Err(unsupported())
        }
        fn changed_files(&mut self, _: ChangeNo, _: Bound) -> Got<Whole<ChangedFile>> {
            Err(unsupported())
        }
        fn activity(&mut self, _: ChangeNo, _: Window) -> Got<Took<ChangeEvent>> {
            Err(unsupported())
        }
        fn checks(&mut self, _: &CommitId, _: Option<&str>) -> Got<Checks> {
            Err(unsupported())
        }
        fn tags(&mut self, _: Bound) -> Got<Whole<Tag>> {
            Err(unsupported())
        }
        fn recent_tags(&mut self, _: NonZeroU32) -> Got<Took<Tag>> {
            Err(unsupported())
        }
        fn resolve_tag(&mut self, _: &TagName) -> Got<CommitId> {
            Err(unsupported())
        }
        fn releases(&mut self, _: Bound) -> Got<Whole<Release>> {
            Err(unsupported())
        }
        fn recent_releases(&mut self, _: NonZeroU32) -> Got<Took<Release>> {
            Err(unsupported())
        }
        fn latest_release(&mut self) -> Got<Option<Release>> {
            Err(unsupported())
        }
        fn release(&mut self, _: &TagName) -> Got<Release> {
            Err(unsupported())
        }
        fn archive(&mut self, _: &CommitId, _: u64, _: &mut dyn std::io::Write) -> Did {
            Err(unsupported())
        }
        fn delta(&mut self, _: Option<&Cursor>, _: Bound) -> Got<ChangeDelta> {
            Err(unsupported())
        }
        fn remote(&mut self, _: Access) -> Got<Remote> {
            Err(unsupported())
        }
    }

    /// A host that runs from a release of `TEHAS_TAG`, so `prepare` needs
    /// nothing of a checkout and the release half has its newest version
    /// already installed.
    fn installed_host(d: &super::super::testing::Dir) {
        d.file(
            format!("versions/{TEHAS_TAG}/VERSION"),
            format!("{TEHAS_TAG}\n").as_str(),
        );
        symlink(format!("versions/{TEHAS_TAG}"), d.0.join("current")).unwrap();
    }

    /// The child of this binary the laws run their update in: one law name,
    /// the host's home, the plan file's name, and the stubs' place. The
    /// child prints `ASK <who> <repo>` for every handle made, `FETCH <repo>
    /// <tag> <file> at=<n>` for every package read (with the stop-or-start
    /// children the stubs had recorded when it answered), `PREPARE ...` or
    /// `HOLDS ...` for the run, the stub's totals before and after one
    /// control restart the child asks for itself, and the product's own
    /// lines on standard error.
    fn run_law(law: &str) {
        let home = PathBuf::from(env::var("TEHAS_ENTRY_HOME").expect("the law's home"));
        let plan = PathBuf::from(env::var("TEHAS_ENTRY_PLAN").expect("the law's plan"));
        let stublog = PathBuf::from(env::var("TEHAS_ENTRY_STUBLOG").expect("the law's stub log"));
        // Every package the fixture answers with is a real published
        // package in shape: a tar.gz whose members stand at the names the
        // plugin's releases publish, made by the host's own tar.
        let named = a_package(&[("dist/wasm/adapter.wasm", WASM_BYTES)]);
        let tampered = a_package(&[("dist/wasm/adapter.wasm", TAMPERED_BYTES)]);
        let (entry_repo, served, fail) = match law {
            "mismatch" => (release_entry().0, tampered, None),
            "unauthorized" => (release_entry().0, named.clone(), Some(Outcome::SignedOut)),
            "feature-off" => (release_entry().0, named.clone(), None),
            "match" | "differ" => (FIX_REPO.to_string(), named.clone(), None),
            "published" | "index" => (FIX_REPO.to_string(), a_package_as_published(), None),
            "no-dist" => (FIX_REPO.to_string(), a_package_without_dist(), None),
            "beyond" => (FIX_REPO.to_string(), a_package_beyond_dist(), None),
            "linked" => (FIX_REPO.to_string(), a_package_with_a_link(), None),
            "parent" => (FIX_REPO.to_string(), a_package_with_a_parent_step(), None),
            "oversized" => (FIX_REPO.to_string(), a_package_over_its_bound(), None),
            "too-many" => (FIX_REPO.to_string(), a_package_of_too_many_files(), None),
            "hardlink" => (FIX_REPO.to_string(), a_package_with_a_hard_link(), None),
            "bomb" => (FIX_REPO.to_string(), a_package_of_too_many_bytes(), None),
            "bad-defaults" => (FIX_REPO.to_string(), named, None),
            other => panic!("no entry law {other}"),
        };
        let fixture = Fixture {
            entry_repo,
            served: Arc::new(served.to_vec()),
            fail: Arc::new(fail),
            asked: Arc::new(Mutex::new(Vec::new())),
            fetched: Arc::new(Mutex::new(Vec::new())),
            stublog,
            world: World::new().release(TEHAS_TAG, &[]),
        };
        let site = fixture.site();
        match law {
            "match" | "differ" | "published" | "index" | "no-dist" | "beyond" | "linked"
            | "parent" | "oversized" | "too-many" | "hardlink" | "bomb" | "bad-defaults" => {
                let host = Host {
                    home,
                    image: String::new(),
                    from: String::new(),
                };
                // The entry's dist hash is the producer's own number: the
                // listing digest the core hasher gives the files the
                // package was packed from, never a hash of the package's
                // raw bytes. Every law of the unpack shapes names that
                // same honest number, so each refusal can rest on nothing
                // but the shape of the package itself.
                let want = if law == "index" {
                    tehas_core::sum::sha256_hex(&an_index())
                } else {
                    tehas_core::plugin::dist::sha256(&named_files())
                };
                let defaults = if law == "bad-defaults" {
                    "{ not the default entries".to_string()
                } else {
                    defaults_of(FIX_REPO, FIX_PLUGIN, FIX_VERSION, &want)
                };
                if law == "differ" {
                    // The ruling's leg: the child says the raw-bytes hash
                    // of the very bytes it serves, and the law compares it
                    // with the entry's number outside, where a failed
                    // comparison reds the law itself.
                    tehas_core::outln!("RAW {}", tehas_core::sum::sha256_hex(&served));
                }
                match holds(&defaults, &host, &site) {
                    Ok(()) => tehas_core::outln!("HOLDS ok"),
                    Err(whys) => {
                        for why in whys {
                            tehas_core::outln!("HOLDS refused: {why}");
                        }
                    }
                }
            }
            _ => {
                let asked = Asked {
                    mode: Mode::Update,
                    to: None,
                    accept: Vec::new(),
                };
                match super::super::prepare(&plan, &asked, &site) {
                    Ok(Prepared::Planned(_)) => tehas_core::outln!("PREPARE planned"),
                    Ok(Prepared::Over) => tehas_core::outln!("PREPARE over"),
                    Err(rc) => tehas_core::outln!("PREPARE rc {rc}"),
                }
            }
        }
        for (by, repo) in fixture.asked.lock().unwrap().iter() {
            tehas_core::outln!("ASK {by} {repo}");
        }
        for (repo, tag, file, at) in fixture.fetched.lock().unwrap().iter() {
            tehas_core::outln!("FETCH {repo} {tag} {file} at={at}");
        }
        tehas_core::outln!("STUBS {}", fixture.stub_lines());
        // The control: the same stub does record a restart when one is
        // asked for, so its silence above says something.
        let control = Command::new(SYSTEMCTL_BIN)
            .args(["--user", "restart", "tehas-control.service"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        tehas_core::outln!("CONTROL ok:{control}");
        tehas_core::outln!("STUBS-AFTER {}", fixture.stub_lines());
    }

    /// The law's child: the same update path, in a process of its own whose
    /// environment says which law it is and where its stubs are.
    #[test]
    fn the_entry_child() {
        let Ok(law) = env::var("TEHAS_ENTRY_LAW") else {
            return;
        };
        run_law(&law);
    }

    /// One law: the update it runs, in a child of this binary, with
    /// recording stubs of the stop-and-start programs first on its PATH and
    /// the plugins feature as the law asks.
    fn spawn(law: &str, d: &super::super::testing::Dir, plugins: bool) -> (Vec<String>, String) {
        let stubs = d.0.join("stubs");
        fs::create_dir_all(&stubs).unwrap();
        for program in [SYSTEMCTL_BIN, DOCKER_BIN] {
            write_exe(
                stubs.join(program),
                format!("#!/bin/sh\necho \"{program} $*\" >> \"$TEHAS_ENTRY_STUBLOG\"\nexit 0\n"),
            )
            .unwrap();
        }
        let path = format!(
            "{}:{}",
            stubs.display(),
            env::var_os("PATH").unwrap_or_default().to_string_lossy()
        );
        let out = Command::new(env::current_exe().expect("the test binary"))
            .args([
                "--exact",
                "update::entry::tests::the_entry_child",
                "--nocapture",
            ])
            .env("TEHAS_ENTRY_LAW", law)
            .env("TEHAS_ENTRY_HOME", d.0.path())
            .env("TEHAS_ENTRY_PLAN", d.0.join("plan"))
            .env("TEHAS_ENTRY_STUBLOG", d.0.join("stublog"))
            .env("PATH", path)
            .env("HOME", d.0.path())
            .env("TEHAS_HOME", d.0.path())
            .env("TEHAS_UPDATE_FROM", "")
            .env("TEHAS_RELEASE_REPO", "")
            .env("TEHAS_PLUGIN", if plugins { "on" } else { "" })
            .env("TEHAS_TEST_FEATURES", "")
            .stdin(Stdio::null())
            .output()
            .expect("the child runs");
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "the child ended {}: {said}{err}",
            out.status.code().unwrap_or(-1)
        );
        (said.lines().map(|l| l.to_string()).collect(), err)
    }

    /// Lines of a law's child that begin with a prefix.
    fn said<'a>(lines: &'a [String], prefix: &str) -> Vec<&'a str> {
        lines
            .iter()
            .map(String::as_str)
            .filter(|l| l.starts_with(prefix))
            .collect()
    }

    /// A package answering for another refuses the update with a reason
    /// naming the package and the hash disagreement, before the update
    /// moves any code, and no stop or restart child was asked for when the
    /// fetch answered or after it.
    #[test]
    fn a_package_that_is_not_the_hash_the_entry_names_refuses_the_update() {
        let d = dir("entry-mismatch");
        installed_host(&d);
        let (lines, err) = spawn("mismatch", &d, true);
        let (repo, tag, package, want) = release_entry();
        assert!(
            lines
                .iter()
                .any(|l| l == &format!("FETCH {repo} {tag} {package} at=0")),
            "the package is read from the entry's own repository, at the tag of its own version, \
             under the name the published packages use: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == &format!("ASK anonymous {repo}")),
            "the fetch asked with no credential: {lines:?}"
        );
        assert!(
            said(&lines, "ASK named").is_empty(),
            "no handle carrying a credential was ever made: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "PREPARE rc 1"),
            "the update is refused: {lines:?}"
        );
        assert!(
            !lines.iter().any(|l| {
                l.starts_with("ASK") && l.ends_with(tehas_core::release::pinned_repo())
            }),
            "the refusal comes before the update moves any code: {lines:?}"
        );
        let got = tehas_core::plugin::dist::sha256(&tampered_files());
        assert!(
            err.contains(&format!(
                "the entry package {package} is refused: its sha256 {got} does not match the entry's {want}"
            )),
            "the refusal names the package and both hashes, the listing digest \
             among them: {err}"
        );
        assert!(
            lines.iter().any(|l| l == "STUBS 0"),
            "nothing was stopped or started, at the fetch or after it: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "CONTROL ok:true"),
            "the control restart ran: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "STUBS-AFTER 1"),
            "the stubs do record a restart, so their silence above means none was asked: {lines:?}"
        );
        // The staging place is gone whatever the answer was.
        let tmp = d.0.join("tmp");
        let left: Vec<String> = fs::read_dir(&tmp)
            .map(|dirs| {
                dirs.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            left.iter().all(|n| !n.starts_with("entry.")),
            "the staging place was left behind: {left:?}"
        );
    }

    /// The fetch asked with no credential, and a repository that answers
    /// 401 to the anonymous read is refused with its named reason: never
    /// retried on a handle that carries one.
    #[test]
    fn a_refusal_of_the_anonymous_fetch_is_named_and_never_retried_with_a_credential() {
        let d = dir("entry-unauthorized");
        installed_host(&d);
        let (lines, err) = spawn("unauthorized", &d, true);
        let (repo, _tag, package, _want) = release_entry();
        let asks: Vec<&str> = said(&lines, "ASK")
            .into_iter()
            .filter(|l| l.ends_with(&repo))
            .collect();
        assert_eq!(
            asks,
            [format!("ASK anonymous {repo}").as_str()],
            "the entry's repository answered one anonymous handle, and no other was made for it"
        );
        let fetches = said(&lines, "FETCH");
        assert_eq!(fetches.len(), 1, "one read, never a retry: {lines:?}");
        assert!(
            lines.iter().any(|l| l == "PREPARE rc 1"),
            "the update is refused: {lines:?}"
        );
        assert!(
            err.contains(&format!(
                "could not fetch the entry package {package} of {repo}: the credential is no longer good"
            )),
            "the refusal names the package, its repository, and the answer: {err}"
        );
        assert!(
            lines.iter().any(|l| l == "STUBS 0"),
            "no unit was stopped or restarted: {lines:?}"
        );
    }

    /// A package whose hash is the entry's own stands: the fetch asks for
    /// the entry's repository, the tag of its own version, and the name the
    /// published packages use, the staging place is written and taken
    /// away, and nothing of the host was stopped or started by then.
    #[test]
    fn a_package_whose_hash_is_the_entry_s_is_fetched_and_stands() {
        let d = dir("entry-match");
        let (lines, _err) = spawn("match", &d, true);
        assert!(
            lines.iter().any(|l| l == "HOLDS ok"),
            "the package whose hash is the entry's is not refused: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l == &format!("FETCH {FIX_REPO} {FIX_TAG} {FIX_PACKAGE} at=0")),
            "the location is derived from the entry's own repository, version and name, \
             and no stop or restart child had been asked for when the fetch answered: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "ASK anonymous o/plugin"),
            "the fetch asked with no credential: {lines:?}"
        );
        assert!(
            said(&lines, "ASK named").is_empty(),
            "no handle carrying a credential was ever made: {lines:?}"
        );
        // The package's unpacked dist listed to the entry's own: the law
        // above stands only because the files were read out of the staged
        // package, so the fetch wrote it whole.
        assert!(
            left_staging(&d).is_empty(),
            "the update's staging place is its own: {:?}",
            left_staging(&d)
        );
    }

    /// Law: the package as the plugin's releases really publish it stands.
    /// Every published package carries its list of digests and the
    /// plugin's manifest at its root beside the dist tree: the check
    /// admits those two plain files by name, holds each to the read bound
    /// of its kind, and reads out and hashes the dist alone. Refusing
    /// them, the check once refused every real package and a plugin host
    /// could not update out.
    #[test]
    fn a_package_as_published_with_its_root_files_beside_the_dist_stands() {
        let d = dir("entry-published");
        let (lines, _err) = spawn("published", &d, true);
        assert!(
            lines.iter().any(|l| l == "HOLDS ok"),
            "the package published whole, root files and dist, is refused: {lines:?}"
        );
        one_fetch(&lines);
        assert!(
            left_staging(&d).is_empty(),
            "the update's staging place is its own: {:?}",
            left_staging(&d)
        );
    }

    /// Law: the entry's dist hash is not the hash of the package's index.
    /// The index lists the manifest beside the dist files, so an entry made
    /// from it names another number and refuses the package it was made of.
    #[test]
    fn an_entry_that_names_the_hash_of_the_package_index_refuses_the_package() {
        let d = dir("entry-index");
        let (lines, _err) = spawn("index", &d, true);
        one_fetch(&lines);
        let got = tehas_core::plugin::dist::sha256(&named_files());
        let want = tehas_core::sum::sha256_hex(&an_index());
        assert!(
            refused(
                &lines,
                &format!("its sha256 {got} does not match the entry's {want}")
            ),
            "the refusal names the dist hash and the index hash: {lines:?}"
        );
    }

    /// The staging places of an update's own left under the host's tmp.
    fn left_staging(d: &super::super::testing::Dir) -> Vec<String> {
        fs::read_dir(d.0.join("tmp"))
            .map(|dirs| {
                dirs.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A refusal the child printed that says `needle`.
    fn refused(lines: &[String], needle: &str) -> bool {
        lines
            .iter()
            .any(|l| l.starts_with("HOLDS refused:") && l.contains(needle))
    }

    /// The one read the fixture package answers with, said as the child
    /// says it.
    fn one_fetch(lines: &[String]) {
        assert!(
            lines
                .iter()
                .any(|l| l == &format!("FETCH {FIX_REPO} {FIX_TAG} {FIX_PACKAGE} at=0")),
            "the package was read once, anonymously: {lines:?}"
        );
    }

    /// The ruling's own leg, red first against a check of raw bytes: the
    /// package whose dist files list to the entry's number stands, even
    /// though the package's own bytes hash to something else entirely. The
    /// child says the raw-bytes hash of the very bytes it serves, and the
    /// law demands the two numbers differ: the check can only pass by
    /// hashing the dist files, never the package.
    #[test]
    fn the_check_holds_the_dist_listing_of_the_package_and_not_the_package_itself() {
        let d = dir("entry-differ");
        let (lines, _err) = spawn("differ", &d, true);
        assert!(
            lines.iter().any(|l| l == "HOLDS ok"),
            "the package whose unpacked dist lists to the entry's hash is not refused: {lines:?}"
        );
        let raw: Vec<&str> = said(&lines, "RAW ");
        assert_eq!(
            raw.len(),
            1,
            "the child named its served bytes once: {lines:?}"
        );
        let listing = tehas_core::plugin::dist::sha256(&named_files());
        assert_ne!(
            raw[0]
                .strip_prefix("RAW ")
                .expect("the word after the mark"),
            listing,
            "the fixture is worthless unless the package's own hash and the \
             listing digest of its dist files differ"
        );
        one_fetch(&lines);
        assert!(
            said(&lines, "ASK named").is_empty(),
            "no handle carrying a credential was ever made: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed all the same: {:?}",
            left_staging(&d)
        );
    }

    /// A package whose dist place holds no file at all is refused: the
    /// entry's hash names files, and this package has none to read them
    /// from. The fetch happened once, and the staging place is gone.
    #[test]
    fn a_package_with_no_file_under_dist_refuses_the_update() {
        let d = dir("entry-nodist");
        let (lines, _err) = spawn("no-dist", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "no file under dist"),
            "a package with an empty dist is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A plain file standing outside dist refuses the unpack, even when
    /// the dist files themselves are the ones the entry names: nothing of
    /// the package may land outside the dist place, so a package that
    /// carries such a file is refused whole.
    #[test]
    fn a_package_that_stands_a_file_outside_dist_refuses_the_update() {
        let d = dir("entry-beyond");
        let (lines, _err) = spawn("beyond", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "outside the dist place"),
            "a file outside dist is refused by that name, over honest dist files: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A link inside the package refuses the unpack: a member answering
    /// for a file of another kind is never read, and never hashed.
    #[test]
    fn a_package_whose_dist_holds_a_link_refuses_the_update() {
        let d = dir("entry-linked");
        let (lines, _err) = spawn("linked", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "the link"),
            "a link in the package is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A member whose name climbs out of the dist place refuses the unpack:
    /// the listing itself carries the parent step, and the check reads it
    /// there and refuses, before any byte of the package is read out.
    #[test]
    fn a_package_whose_file_climbs_out_of_the_dist_place_refuses_the_update() {
        let d = dir("entry-parent");
        let (lines, _err) = spawn("parent", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "outside the dist place"),
            "a name that climbs out of dist is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A dist file the listing sizes past the read bound of its kind
    /// refuses the unpack: the bound is read from the listing, so the
    /// oversized member is refused before its bytes are read out at all.
    #[test]
    fn a_package_whose_file_is_over_its_bound_refuses_the_update() {
        let d = dir("entry-oversized");
        let (lines, _err) = spawn("oversized", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "over the read bound"),
            "a file past the bound of its kind is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A package holding more files under dist than the check counts is
    /// refused as a flood: the count is taken from the listing, and no
    /// member of such a package is read out.
    #[test]
    fn a_package_holding_more_files_than_the_check_counts_refuses_the_update() {
        let d = dir("entry-toomany");
        let (lines, _err) = spawn("too-many", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "files under dist"),
            "a flood of dist files is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// A hard link inside the package refuses the unpack as the other
    /// links do: bytes answering twice are not two files of a dist, and
    /// the check reads neither.
    #[test]
    fn a_package_whose_dist_holds_a_hard_link_refuses_the_update() {
        let d = dir("entry-hardlink");
        let (lines, _err) = spawn("hardlink", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "the hard link"),
            "a hard link in the package is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// Members each whole within the bound of its kind, together past the
    /// bound of the whole dist, refuse the unpack: the sizes are read from
    /// the listing, and no member of such a package is read out at all.
    #[test]
    fn a_package_whose_dist_together_is_over_its_bound_refuses_the_update() {
        let d = dir("entry-bomb");
        let (lines, _err) = spawn("bomb", &d, true);
        one_fetch(&lines);
        assert!(
            refused(&lines, "bytes under dist"),
            "a dist over the bound of the whole is refused by that name: {lines:?}"
        );
        assert!(
            left_staging(&d).is_empty(),
            "the staging place was removed: {:?}",
            left_staging(&d)
        );
    }

    /// With the plugins feature off, the update asks the entries'
    /// repositories nothing and goes on with its run.
    #[test]
    fn with_the_plugins_feature_off_the_update_asks_the_entries_nothing() {
        let d = dir("entry-feature-off");
        installed_host(&d);
        let (lines, _err) = spawn("feature-off", &d, false);
        let (repo, _tag, _package, _want) = release_entry();
        assert!(
            !lines
                .iter()
                .any(|l| l.starts_with("ASK") && l.ends_with(&repo)),
            "the entries' repository was asked nothing: {lines:?}"
        );
        assert!(
            said(&lines, "FETCH").is_empty(),
            "no entry package was fetched: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "PREPARE planned"),
            "the update went on with its run: {lines:?}"
        );
    }

    /// Default entries that do not parse refuse the entry packages with a
    /// named reason: the update cannot check a package against a file it
    /// cannot read.
    #[test]
    fn default_entries_that_do_not_parse_refuse_the_entry_packages() {
        let d = dir("entry-bad-defaults");
        let (lines, _err) = spawn("bad-defaults", &d, true);
        assert!(
            lines.iter().any(|l| {
                l.starts_with("HOLDS refused: update: the release's default entries are refused")
            }),
            "an unreadable release file refuses the check by name: {lines:?}"
        );
        assert!(
            said(&lines, "FETCH").is_empty(),
            "nothing is fetched from an unreadable release file: {lines:?}"
        );
    }
}
