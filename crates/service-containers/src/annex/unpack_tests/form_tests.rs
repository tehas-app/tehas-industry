//! The standard's form of a release (§11a): all of its tarball is below one
//! top folder, and each rule of that folder refuses on its own.

use super::*;
use crate::annex::form::Form;
use settings::view::annex::{Plant, Spec};

const TAG: &str = "v1.1.0-rc.2";
const TOP: &str = "tehas-annex-obeya-v1.1.0-rc.2";
const HEX: &str = "0123456789abcdef0123456789abcdef01234567\n";

fn standard() -> Form<'static> {
    Form::found(SPEC, TAG, |f| f.starts_with("tehas-annex-obeya-"))
}

/// The entries of a good package, each path below the top folder.
fn good() -> Vec<(String, Vec<u8>)> {
    let own = [
        ("VERSION", format!("{TAG}\n").into_bytes()),
        ("COMMIT", HEX.as_bytes().to_vec()),
        ("LICENSE", b"a licence".to_vec()),
        ("bin/tehas-obeya", PROGRAM.to_vec()),
    ];
    let plugin = room_files(true).into_iter();
    own.into_iter()
        .map(|(p, b)| (p.to_owned(), b))
        .chain(plugin.map(|(p, b)| (format!("plugin/room/{p}"), b)))
        .collect()
}

fn at_top(files: &[(String, Vec<u8>)], extra: &[Entry<'_>]) -> Vec<u8> {
    let paths: Vec<String> = files.iter().map(|(p, _)| format!("{TOP}/{p}")).collect();
    let mut entries: Vec<Entry<'_>> = paths
        .iter()
        .zip(files)
        .map(|(p, (_, b))| file(p.as_bytes(), b))
        .collect();
    entries.extend(extra.iter().map(|e| Entry { ..*e }));
    tarball(&entries)
}

fn read(data: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let (_d, bin) = place("form");
    let [name, ..] = standard().files("x86_64");
    let plugins = unpack(SPEC, data, standard().tarball(&name), VERSION, &bin);
    if plugins.is_err() {
        assert!(!bin.exists(), "a refusal leaves nothing");
    }
    let plugins = plugins?;
    Ok((
        std::fs::read(bin.join(SPEC.program)).unwrap(),
        plugins.len(),
    ))
}

fn refuses(data: &[u8], want: &str) {
    let e = read(data).expect_err(want);
    assert!(e.contains(want), "{e:?} does not say {want:?}");
}

#[test]
fn a_package_in_one_top_folder_is_unpacked_and_vouched() {
    let folders = [
        format!("{TOP}/"),
        format!("{TOP}/bin/"),
        format!("{TOP}/plugin/"),
    ];
    let folders: Vec<_> = folders
        .iter()
        .map(|p| other(p.as_bytes(), EntryType::Directory))
        .collect();
    for extra in [&[][..], &folders] {
        assert_eq!(read(&at_top(&good(), extra)), Ok((PROGRAM.to_vec(), 1)));
    }
}

#[test]
fn an_entry_outside_the_top_folder_is_refused() {
    let outside = [
        "tehas-obeya",
        "plugin/room/x",
        "tehas-annex-obeya-v1.1.0/bin/x",
        "tehas-annex-obeya-v1.1.0-rc.20/bin/x",
        "/tehas-annex-obeya-v1.1.0-rc.2/bin/x",
        "./tehas-annex-obeya-v1.1.0-rc.2/bin/x",
    ];
    for path in outside {
        let data = at_top(&good(), &[file(path.as_bytes(), b"x")]);
        refuses(&data, "everything in it is under one folder");
    }
}

#[test]
fn each_file_of_the_top_folder_has_to_be_there_once() {
    for name in ["VERSION", "COMMIT", "LICENSE"] {
        let mut files = good();
        files.retain(|(p, _)| p != name);
        refuses(&at_top(&files, &[]), &format!("holds no {name}"));
        let path = format!("{TOP}/{name}");
        let link = Entry {
            link: Some("bin/tehas-obeya"),
            ..other(path.as_bytes(), EntryType::Symlink)
        };
        refuses(&at_top(&files, &[link]), "is a symbolic link");
        let (_, again) = good().into_iter().find(|(p, _)| p == name).unwrap();
        let twice = at_top(&good(), &[file(path.as_bytes(), &again)]);
        refuses(&twice, "twice in its top folder");
    }
}

#[test]
fn version_is_the_tag_and_commit_a_commit() {
    let wrong = [
        ("VERSION", "v1.1.0-rc.1\n", "VERSION is not the one line"),
        ("VERSION", TAG, "VERSION is not the one line"),
        ("VERSION", "v1.1.0-rc.2\n\n", "VERSION is not the one line"),
        ("COMMIT", "main\n", "COMMIT is not the commit"),
        ("COMMIT", &HEX.to_uppercase(), "COMMIT is not the commit"),
        ("COMMIT", HEX.trim_end(), "COMMIT is not the commit"),
    ];
    for (name, text, want) in wrong {
        let mut files = good();
        let at = files.iter_mut().find(|(p, _)| p == name).unwrap();
        at.1 = text.as_bytes().to_vec();
        refuses(&at_top(&files, &[]), want);
    }
    let mut files = good();
    files[2].1 = vec![b'x'; 1024 * 1024 + 1];
    refuses(&at_top(&files, &[]), "LICENSE is more than");
}

#[test]
fn nothing_else_is_in_the_top_folder() {
    let others: [&[u8]; 9] = [
        b"README.md",
        b"bin/other",
        b"tehas-obeya",
        b"bin/../x",
        b"etc/",
        b"/plugin/room/x",
        b"./plugin/room/x",
        b"VERSION/",
        b"\xff",
    ];
    for path in others {
        let path = [TOP.as_bytes(), b"/", path].concat();
        refuses(
            &at_top(&good(), &[file(&path, b"x")]),
            "it may hold only VERSION, COMMIT, LICENSE, bin/tehas-obeya and files under plugin/",
        );
    }
    let mut files = good();
    files.retain(|(p, _)| p != "bin/tehas-obeya");
    refuses(&at_top(&files, &[]), "holds no bin/tehas-obeya");
    let program = format!("{TOP}/bin/{}", SPEC.program);
    let twice = at_top(&good(), &[file(program.as_bytes(), b"x")]);
    refuses(&twice, "holds more than bin/tehas-obeya");
    for folder in ["", "bin"] {
        let path = format!("{TOP}/{folder}");
        let as_file = at_top(&good(), &[file(path.as_bytes(), b"x")]);
        refuses(&as_file, "in its top folder is an");
    }
    let bin = format!("{TOP}/bin");
    let full = Entry {
        kind: EntryType::Directory,
        ..file(bin.as_bytes(), b"x")
    };
    refuses(
        &at_top(&good(), &[full]),
        "in its top folder is a directory",
    );
}

#[test]
fn neither_form_is_read_as_the_other() {
    refuses(
        &tarball(&[file(b"tehas-obeya", PROGRAM)]),
        "everything in it is under one folder",
    );
    let (_d, bin) = place("form-flat");
    let e = unpack(SPEC, &at_top(&good(), &[]), NAME, VERSION, &bin).unwrap_err();
    assert!(e.contains("besides tehas-obeya it may hold only"), "{e}");
}

/// Obeya's names choose the form, the older one first when both are there; an
/// annex the settings register has the standard's alone.
#[test]
fn the_names_choose_the_form() {
    let chosen = |spec: &Spec, there: &dyn Fn(&str) -> bool| {
        let form = Form::found(spec, TAG, there);
        let [name, ..] = form.files("x86_64");
        (form.named.to_owned(), form.tarball(&name).program("p"))
    };
    let older = ("tehas-obeya".to_owned(), "p".to_owned());
    let standard = ("tehas-annex-obeya".to_owned(), "bin/p".to_owned());
    let has = |named: &str| {
        let requires = format!("{named}-{TAG}-requires.json");
        move |f: &str| f == requires
    };
    assert_eq!(chosen(SPEC, &has("tehas-obeya")), older);
    assert_eq!(chosen(SPEC, &has("tehas-annex-obeya")), standard);
    assert_eq!(chosen(SPEC, &|_| true), older);
    assert_eq!(chosen(SPEC, &|_| false), older);
    let own = Spec {
        plant: Plant::Own,
        ..*SPEC
    };
    for there in [true, false] {
        assert_eq!(chosen(&own, &|_| there), standard);
    }
    assert_eq!(chosen(&own, &has("tehas-obeya")), standard);
}

/// What minisign writes for a key made here: the public key's file, and the
/// signature of `data` as `word`'s `file` of [`TAG`].
fn signed(word: &str, data: &[u8], file: &str) -> (String, String) {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use blake2::{Blake2b512, Digest};
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    let key = Ed25519KeyPair::from_seed_unchecked(&[29; 32]).unwrap();
    let public = key.public_key().as_ref();
    let line =
        |algorithm: &[u8], rest: &[u8]| STANDARD.encode([algorithm, &public[..8], rest].concat());
    let comment = format!("{word} {TAG} {file}");
    let sig = key.sign(&Blake2b512::digest(data));
    let whole = key.sign(&[sig.as_ref(), comment.as_bytes()].concat());
    (
        format!("untrusted comment: a key\n{}\n", line(b"Ed", public)),
        format!(
            "untrusted comment: a signature\n{}\ntrusted comment: {comment}\n{}\n",
            line(b"ED", sig.as_ref()),
            STANDARD.encode(whole.as_ref())
        ),
    )
}

/// Both of a release's signatures have to be made with the word of its form:
/// the repository's name, or the program's in the older form. The other word
/// is refused in either of them.
#[test]
fn the_signatures_have_the_word_of_the_form() {
    use sha2::{Digest, Sha256};
    let older = Form::found(SPEC, TAG, |_| true);
    let (data, declared) = (at_top(&good(), &[]), b"{}".as_slice());
    let words = ["tehas-annex-obeya", SPEC.program];
    let cases = [(0, 0), (0, 1), (1, 0), (1, 1)];
    let cases = cases.map(|(a, b)| (words[a], words[b]));
    let of = |form| cases.map(|(tarball_as, declared_as)| (form, tarball_as, declared_as));
    for (form, tarball_as, declared_as) in of(standard()).into_iter().chain(of(older)) {
        let [tar, sum, sig] = form.files("x86_64");
        let [requires, requires_sig] = form.requires();
        let (_d, dir) = place("signed");
        std::fs::create_dir_all(&dir).unwrap();
        let (key, of_tarball) = signed(tarball_as, &data, &tar);
        let (_, of_declared) = signed(declared_as, declared, &requires);
        let hash: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for (name, bytes) in [
            (&tar, data.as_slice()),
            (&sum, format!("{hash}  {tar}\n").as_bytes()),
            (&sig, of_tarball.as_bytes()),
            (&requires, declared),
            (&requires_sig, of_declared.as_bytes()),
        ] {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let read = crate::annex::checked(form, &dir, &key, "x86_64").map(|c| c.tarball);
        if (tarball_as, declared_as) == (form.named, form.named) {
            assert_eq!(read.as_deref(), Ok(data.as_slice()));
        } else {
            let e = read.expect_err("the other form's word");
            assert!(e.contains(": signed as "), "{e}");
        }
    }
}
