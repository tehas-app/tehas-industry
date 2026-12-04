//! vipune in Obeya's container, and the embedding model it reads
//! (tehas-industry#2364). Obeya v1.1.0-beta.2 keeps its `memory = "vipune"`
//! in `vipune` 0.20.3, which it runs as `vipune` on its `PATH`, and reads
//! one model placed ahead of time, read only, under
//! `<state>/vipune-models` as the Hugging Face hub lays it out: the model
//! and revision tehas-obeya's `crates/obeya/tests/vipune-samples/MANIFEST`
//! names, its ref file holding the revision with no newline at the end.
//! vipune never downloads a model, and Obeya stops at start when it is not
//! in place.
//!
//! Both are fetched as strictly as Obeya's own release is: [`VipunePin`] names
//! the one vipune release and the one model revision, and the SHA-256 of
//! every file taken, here in the program, not read from where the files
//! come from. vipune's releases carry no signature, so the sums pinned
//! here are what holds them: the tarball's, and the program's inside it.
//! Everything is kept in a folder of root's alone, beside Obeya's releases
//! ([`super::releases`]), never in the industry user's home; a file that
//! does not have its pinned sum stops the apply before any container is
//! touched, and the model is checked again in the container before it is
//! put in place.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::machine::{self, Built, in_root, root, unless};
use crate::workshop::Put;
use provision::Service;
use provision::create::{Runner, Step};
use provision::layout::Layout;

/// The program's name, in its tarball and in the container's
/// `/usr/local/bin`, where Obeya's unit finds it on its `PATH`.
pub const PROGRAM: &str = "vipune";

/// Where the model is placed in Obeya's state, `<state>/vipune-models`,
/// as Obeya reads it.
const MODELS: &str = "vipune-models";

/// Where the model is put together and checked in the container before it
/// is moved to [`MODELS`]: a folder of root's under `/var/lib`, outside
/// Obeya's state, which Obeya's user could write.
const STAGED: &str = "-vipune-models.new";

/// The largest program the tarball may hold: vipune is one binary of
/// tens of MiB.
const PROGRAM_MAX: u64 = 256 * 1024 * 1024;

/// The most bytes `xz` may give back for the tarball unpacked: the program
/// and its few text files.
const UNPACKED_MAX: usize = 512 * 1024 * 1024;

/// The largest model file taken.
const MODEL_FILE_MAX: u64 = 1 << 30;

/// How long one model file may take to download.
const MODEL_FILE_TIME: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// One build of vipune for an architecture: the SHA-256 of its release
/// tarball, and of the program in it.
#[derive(Clone, Copy, Debug)]
pub struct VipuneBuild<'a> {
    /// The architecture as [`provision::layout::arch`] names it.
    pub arch: &'a str,
    pub tarball_sha256: &'a str,
    pub program_sha256: &'a str,
}

/// One file of the model, by its path in the revision's snapshot.
#[derive(Clone, Copy, Debug)]
pub struct ModelFile<'a> {
    pub path: &'a str,
    pub sha256: &'a str,
}

/// The vipune release and the model industry installs in Obeya's
/// container, and the sum of every file taken.
#[derive(Clone, Copy, Debug)]
pub struct VipunePin<'a> {
    /// The repository vipune is released from, `owner/name`.
    pub repo: &'a str,
    /// vipune's version: its release is the tag `v<version>`.
    pub version: &'a str,
    pub builds: &'a [VipuneBuild<'a>],
    /// The model, `owner/name` on Hugging Face, and its revision.
    pub model: &'a str,
    pub revision: &'a str,
    pub files: &'a [ModelFile<'a>],
}

/// What Obeya v1.1.0-beta.2 reads, as its `MANIFEST` names it: vipune
/// 0.20.3, and `BAAI/bge-small-en-v1.5` at the revision vipune 0.20.3 pins.
/// The tarballs' sums are the ones the release's own `.sha256` files name;
/// the programs' were read from those tarballs; the model's agree with the
/// ones the vendored tehas pins for the same revision
/// (`vendor/tehas/host/versions.env`). Each was compared with its download
/// on 2026-12-04.
pub const VIPUNE_PIN: VipunePin<'static> = VipunePin {
    repo: "randomm/vipune",
    version: "0.20.3",
    builds: &[
        VipuneBuild {
            arch: "x86_64",
            tarball_sha256: "eb080428002adabe4c5909172208fc455515ac798ea82fe0edbe5ee9d8873730",
            program_sha256: "12a342832eb920f430935e5025e75c131c44a4b5ad16fc58f732b4843b3451c8",
        },
        VipuneBuild {
            arch: "aarch64",
            tarball_sha256: "0284f590e808ae128d924d1722cba2ee64b80850e222c7fcd215fa7e7334338d",
            program_sha256: "57320018ed8f53a7382a15cad1d6bd7c093be0a8b258b5eb42086f5632ff61ca",
        },
    ],
    model: "BAAI/bge-small-en-v1.5",
    revision: "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a",
    files: &[
        ModelFile {
            path: "onnx/model.onnx",
            sha256: "828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35",
        },
        ModelFile {
            path: "tokenizer.json",
            sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
        },
    ],
};

impl VipunePin<'_> {
    /// The release's tag.
    pub fn tag(&self) -> String {
        format!("v{}", self.version)
    }

    /// The tarball of `arch`, as vipune's release names it.
    pub fn tarball(arch: &str) -> String {
        format!("{PROGRAM}-{arch}-unknown-linux-gnu.tar.xz")
    }

    /// The program's path in the tarball of `arch`.
    fn member(arch: &str) -> String {
        format!("{PROGRAM}-{arch}-unknown-linux-gnu/{PROGRAM}")
    }

    /// The model's folder under the hub, as the hub names it.
    pub fn model_dir(&self) -> String {
        format!("models--{}", self.model.replace('/', "--"))
    }

    /// Where `file` of the pinned revision is downloaded from.
    pub fn model_url(&self, file: &str) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{file}",
            self.model, self.revision
        )
    }

    fn build(&self, arch: &str) -> Result<&VipuneBuild<'_>, String> {
        self.builds
            .iter()
            .find(|b| b.arch == arch)
            .ok_or_else(|| format!("no build is pinned for {arch}"))
    }

    /// Every name the pin puts in a path or a command, checked: a version,
    /// a model and a revision of plain characters, sums of 64 lowercase hex
    /// digits, and model files whose paths stay in the snapshot.
    fn check(&self) -> Result<(), String> {
        let plain = |s: &str, more: &[u8]| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b) || more.contains(&b))
        };
        let hex = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        let ok = plain(self.version, b"")
            && plain(self.repo, b"/")
            && self.model.split('/').count() == 2
            && self
                .model
                .split('/')
                .all(|p| plain(p, b"") && p != "." && p != "..")
            && self.revision.len() == 40
            && self.revision.bytes().all(|b| b.is_ascii_hexdigit())
            && self
                .builds
                .iter()
                .all(|b| plain(b.arch, b"") && hex(b.tarball_sha256) && hex(b.program_sha256))
            && !self.files.is_empty()
            && self.files.iter().all(|f| {
                hex(f.sha256)
                    && f.path
                        .split('/')
                        .all(|p| plain(p, b"") && p != "." && p != "..")
            });
        if ok {
            Ok(())
        } else {
            Err("the pin does not read".to_owned())
        }
    }

    /// What the container is given, as a record for the apply's digest:
    /// every file is checked to have its sum before anything is installed,
    /// so the sums stand for the bytes.
    fn record(&self, arch: &str) -> Result<String, String> {
        let b = self.build(arch)?;
        let mut out = format!(
            "{PROGRAM} {} {arch} {}\nmodel {} {}\n",
            self.version, b.program_sha256, self.model, self.revision
        );
        for f in self.files {
            out.push_str(&format!("{}  {}\n", f.sha256, f.path));
        }
        Ok(out)
    }

    /// The lines `sha256sum --check` reads for the model's files, as a
    /// `printf` of the shell writes them, from the snapshot's folder.
    fn sums_printf(&self) -> String {
        let mut out = "printf '%s  %s\\n'".to_owned();
        for f in self.files {
            out.push_str(&format!(" {} {}", f.sha256, f.path));
        }
        out
    }
}

/// What is ready on the host for the container: the folder that holds the
/// program, and the model's files by their paths in the snapshot, all of
/// it checked against the pin and root's alone.
pub struct VipuneReady {
    pub bin: PathBuf,
    pub model: PathBuf,
    /// What the apply's digest takes for vipune and its model.
    pub record: String,
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `data` is what `want` sums to, or why not, naming `name`.
fn sums_to(name: &str, data: &[u8], want: &str) -> Result<(), String> {
    let got = sha256_hex(data);
    if got == want {
        Ok(())
    } else {
        Err(format!(
            "{name}: its SHA-256 is {got}, not {want}, the one industry pins: \
             nothing of it is installed"
        ))
    }
}

/// Where vipune's releases and its model are kept on the host: beside
/// Obeya's releases, in their folder of root's alone.
pub fn vipune_kept(l: &Layout, pin: &VipunePin<'_>) -> (PathBuf, PathBuf) {
    let at = super::releases(l);
    (
        at.join(format!("{PROGRAM}-{}", pin.version)),
        at.join(format!("{PROGRAM}-model-{}", pin.revision)),
    )
}

/// vipune's program of `arch` and the model, each downloaded only when it
/// is not kept with its pinned sum, checked against the pin, and seen to be
/// root's alone and those bytes right before they are installed. A file
/// whose sum is not the pinned one stops it, and is not kept.
pub fn fetch<R: Runner>(
    r: &R,
    l: &Layout,
    pin: &VipunePin<'_>,
    arch: &str,
    say: &mut impl FnMut(&str),
) -> Result<VipuneReady, String> {
    pin.check()?;
    let build = pin.build(arch)?;
    let (dir, model) = vipune_kept(l, pin);
    super::make_private(&super::releases(l))?;
    super::make_private(&dir)?;
    let tarball = VipunePin::tarball(arch);
    let at = dir.join(&tarball);
    let data = match std::fs::read(&at) {
        Ok(data) if sha256_hex(&data) == build.tarball_sha256 => data,
        _ => {
            super::clear(&at)?;
            say(&format!("download vipune {} for {arch}", pin.version));
            provision::github::download_release(
                r,
                pin.repo,
                &pin.tag(),
                std::slice::from_ref(&tarball),
                &dir,
                &provision::github::Reach::Anonymous,
            )?;
            let data = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
            if let Err(e) = sums_to(&tarball, &data, build.tarball_sha256) {
                let _ = std::fs::remove_file(&at);
                return Err(e);
            }
            data
        }
    };
    say(&format!("{tarball}: the SHA-256 industry pins"));
    let program = program_in(r, &at, arch)?;
    sums_to(
        &format!("{} in {tarball}", VipunePin::member(arch)),
        &program,
        build.program_sha256,
    )?;
    drop(data);
    // Written again on every run, from the bytes just checked.
    let bin = dir.join("bin");
    super::clear(&bin)?;
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&bin)
            .map_err(|e| format!("{}: {e}", bin.display()))?;
    }
    super::write_program(&bin, PROGRAM, &program)?;
    as_checked(l, &bin.join(PROGRAM), build.program_sha256)?;

    super::make_private(&model)?;
    for f in pin.files {
        let at = model.join(f.path);
        let ok = std::fs::read(&at).is_ok_and(|d| sha256_hex(&d) == f.sha256);
        if !ok {
            super::clear(&at)?;
            let url = pin.model_url(f.path);
            say(&format!("download {} {}", pin.model, f.path));
            let data = r
                .fetch_pinned(&url, MODEL_FILE_MAX, MODEL_FILE_TIME)?
                .ok_or_else(|| format!("{url}: missing or refused (404 or 403)"))?;
            sums_to(&format!("{} {}", pin.model, f.path), &data, f.sha256)?;
            write_file(&at, &data)?;
        }
        as_checked(l, &at, f.sha256)?;
    }
    say(&format!(
        "vipune {} and {} at {}: the SHA-256 industry pins for each file",
        pin.version, pin.model, pin.revision
    ));
    Ok(VipuneReady {
        bin,
        model,
        record: pin.record(arch)?,
    })
}

/// The program in the checked tarball at `at`: `xz` unpacks it, and the
/// one entry that is the program is read in-process. The caller checks its
/// sum, so what `xz` gives back decides nothing that is installed.
fn program_in<R: Runner>(r: &R, at: &Path, arch: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let path = at.display().to_string();
    let name = at
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let args: Vec<String> = ["--decompress", "--stdout", "--", path.as_str()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let out = r
        .ask_capped("xz", &args, UNPACKED_MAX)
        .map_err(|e| format!("xz: {e}"))?;
    if !out.ok() || out.stdout.len() > UNPACKED_MAX {
        return Err(format!("xz could not unpack {name}: {}", out.stderr));
    }
    let member = VipunePin::member(arch);
    let unreadable = |e: std::io::Error| format!("{name} does not read as a tarball: {e}");
    let mut archive = tar::Archive::new(out.stdout.as_slice());
    for entry in archive.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        if *entry.path_bytes() != *member.as_bytes() {
            continue;
        }
        if entry.header().entry_type() != tar::EntryType::Regular {
            return Err(format!("{name}: {member} is not a regular file"));
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(PROGRAM_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() as u64 > PROGRAM_MAX {
            return Err(format!("{name}: {member} is more than {PROGRAM_MAX} bytes"));
        }
        return Ok(bytes);
    }
    Err(format!("{name} holds no {member}"))
}

/// `at`, right before it is installed: only root can change it or a folder
/// above it, and its bytes still have the pinned sum.
fn as_checked(l: &Layout, at: &Path, want: &str) -> Result<(), String> {
    provision::layout::roots_alone(l, at).map_err(|(path, why)| {
        format!(
            "{} {why}: root installs nothing another user could change or move",
            path.display()
        )
    })?;
    let got = std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))?;
    sums_to(&at.display().to_string(), &got, want)
}

/// `data` at `at`, mode 0644, by a rename from a file made new; its folders
/// made as they are needed, mode 0755.
fn write_file(at: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let failed = |e: std::io::Error| format!("{}: {e}", at.display());
    if let Some(dir) = at.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(failed)?;
    }
    let name = at
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let new = at.with_file_name(format!(".{name}.new"));
    super::clear(&new)?;
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&new)
        .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, at));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        failed(e)
    })
}

/// The steps that put vipune and its model in Obeya's container, after
/// Obeya's program: the program by a rename, then checked in place against
/// its pinned sum; the model put together in a folder of root's, checked
/// there against the pinned sums, and only then moved to [`MODELS`] in the state,
/// root's and read only. The staging folder goes first on every run; the
/// model's other steps are skipped while the placed model is root's alone
/// and checks out.
pub fn steps(ready: &VipuneReady, pin: &VipunePin<'_>, arch: &str) -> Built<Vec<Step>> {
    let on = Service::Obeya;
    pin.check()?;
    let build = pin.build(arch)?;
    let installed = format!("/usr/local/bin/{PROGRAM}");
    let mut out = vec![
        machine::install(on, &ready.bin, PROGRAM)?,
        in_root(
            &format!(
                "check vipune {} against the SHA-256 industry pins",
                pin.version
            ),
            on,
            &[
                "sh",
                "-c",
                &format!(
                    "printf '%s  %s\\n' {} {installed} | sha256sum --check --strict --quiet",
                    build.program_sha256
                ),
            ],
        )?,
    ];
    let models = format!("{}/{MODELS}", super::STATE);
    let staged = format!("{}{STAGED}", super::STATE);
    let (models, staged) = (models.as_str(), staged.as_str());
    let repo = pin.model_dir();
    let rev = pin.revision;
    let snapshot = |base: &str| format!("{base}/hub/{repo}/snapshots/{rev}");
    let reference = |base: &str| format!("{base}/hub/{repo}/refs/{rev}");
    let check = |base: &str| {
        format!(
            "cd {} && {} | sha256sum --check --strict --quiet",
            snapshot(base),
            pin.sums_printf()
        )
    };
    // Obeya's user can write Obeya's state, the folder above the placed
    // model: the model is kept only when all of it is root's, written by no
    // group and no other user, and plain files and folders, seen before any
    // of it is read, so root sums no copy of that user's and reads no FIFO
    // or device it planted. Anything else is replaced.
    let placed = root(&[
        "sh",
        "-c",
        &format!(
            "test -d {models} && test ! -L {models} && test -z \"$(find {models} \\( ! -user root \
             -o ! -group root -o -perm /022 -o ! \\( -type f -o -type d \\) \\) -print -quit)\" \
             && {} && test \"$(cat {})\" = {rev}",
            check(models),
            reference(models)
        ),
    ])?;
    let mut dirs = vec![
        staged.to_owned(),
        format!("{staged}/hub"),
        format!("{staged}/hub/{repo}"),
        format!("{staged}/hub/{repo}/refs"),
        format!("{staged}/hub/{repo}/snapshots"),
        snapshot(staged),
    ];
    for f in pin.files {
        let mut at = snapshot(staged);
        let parts: Vec<&str> = f.path.split('/').collect();
        for p in &parts[..parts.len().saturating_sub(1)] {
            at = format!("{at}/{p}");
            if !dirs.contains(&at) {
                dirs.push(at.clone());
            }
        }
    }
    // What a run that stopped part way left is taken away on every run,
    // whether the placed model is kept or not.
    out.push(in_root(
        "make room for vipune's model",
        on,
        &["rm", "-rf", staged],
    )?);
    let mut model = vec![{
        let mut cmd = vec!["install", "-d", "-m", "0755", "-o", "root", "-g", "root"];
        cmd.extend(dirs.iter().map(String::as_str));
        in_root("make the folders of vipune's model", on, &cmd)?
    }];
    for f in pin.files {
        model.push(machine::push(
            &format!("push {} {}", pin.model, f.path),
            on,
            &ready.model.join(f.path),
            &format!("{}/{}", snapshot(staged), f.path),
            false,
        )?);
    }
    model.extend([
        machine::put_in(
            on,
            &Put {
                path: reference(staged),
                owner: "root",
                mode: "0644",
                // The revision with no newline at the end, as Obeya and
                // vipune read it.
                text: rev.to_owned(),
            },
        )?,
        in_root(
            "make vipune's model root's",
            on,
            &["chown", "-R", "--no-dereference", "root:root", staged],
        )?,
        in_root(
            "make vipune's model read only",
            on,
            &["chmod", "-R", "u=rwX,go=rX", staged],
        )?,
        in_root(
            &format!("check {} against the SHA-256 industry pins", pin.model),
            on,
            &["sh", "-c", &check(staged)],
        )?,
        in_root(
            "put vipune's model in place",
            on,
            &[
                "sh",
                "-c",
                &format!("rm -rf {models} && mv -T {staged} {models}"),
            ],
        )?,
    ]);
    out.extend(model.into_iter().map(|s| unless(s, on, placed.clone())));
    Ok(out)
}
