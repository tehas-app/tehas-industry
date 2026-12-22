//! Who writes which file, read from the lines that Incus gets in a whole
//! create and a whole upgrade.

use std::path::Path;

/// The words that change a file, in a shell's script.
const WRITES: [&str; 14] = [
    "chmod", "chown", "cp", "dd", "install", "ln", "mkdir", "mv", "rm", "rmdir", "sed", "tar",
    "tee", "touch",
];

/// A line without the quotes that a shell line gives its words.
fn plain(line: &[String]) -> String {
    line.join(" ").replace('\'', "")
}

/// What the line `text` has root do in the machine: the command, without the
/// limit it may run under, or the whole line of Incus's file interface. None
/// for a command that a user runs.
fn roots(text: &str) -> Option<String> {
    let Some(at) = text.find("incus exec ") else {
        return Some(text.to_owned());
    };
    let (_, guest) = text[at..].split_once(" -- ")?;
    if guest.starts_with("/usr/sbin/runuser -u ") {
        return None;
    }
    let mut words: Vec<&str> = guest.split(' ').collect();
    if words[0] == "timeout" && words.get(1).is_some_and(|w| w.starts_with("--kill-after")) {
        words.drain(..3);
    }
    Some(words.join(" "))
}

/// Whether a shell's `script` holds a word that changes a file, or sends
/// output into one.
fn writes(script: &str) -> bool {
    script
        .replace(">/dev/null", "")
        .replace("2>&1", "")
        .split(|c: char| c.is_whitespace() || ";&|()\"".contains(c))
        .any(|w| WRITES.contains(&w) || w.contains('>'))
}

/// Whether root's `guest`, of the line `text`, works in `folder`.
fn reaches(text: &str, guest: &str, folder: &str) -> bool {
    let words: Vec<&str> = guest.split_whitespace().collect();
    let acts = words.contains(&"-exec") || words.contains(&"-delete");
    let inside = format!("{folder}/");
    // A walk from above comes by the folder, unless it is told to pass it.
    let walks = match words[0] {
        "find" if guest.contains(&format!("-path {folder} -prune")) => return false,
        "find" => acts,
        "chown" | "chmod" => words.contains(&"-R"),
        _ => false,
    };
    let above = |w: &str| w.starts_with('/') && Path::new(folder).starts_with(w);
    if walks && words.iter().any(|w| above(w)) {
        return true;
    }
    // The folder itself is made in one that is root's.
    let makes = words[0] == "useradd"
        || (guest.starts_with("install -d ") && words.last() == Some(&folder));
    let reads = match words[0] {
        "test" | "cat" | "id" => true,
        "find" => !acts,
        "sh" | "bash" => !writes(guest),
        _ => false,
    };
    let named = text.contains(&inside) || text.split_whitespace().any(|w| w == folder);
    named && !reads && (text.contains(&inside) || !makes)
}

/// The folders that root's `lines` give to a user of a machine: each home
/// made with its user, and each folder made for one.
pub fn users_folders(lines: &[Vec<String>]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for guest in lines.iter().filter_map(|l| roots(&plain(l))) {
        let words: Vec<&str> = guest.split_whitespace().collect();
        let Some(last) = words.last() else {
            continue;
        };
        let owner = words.windows(2).find(|w| w[0] == "-o").map(|w| w[1]);
        let made = if words[0] == "useradd" && words.contains(&"--create-home") {
            format!("/home/{last}")
        } else if words[0] == "install" && owner.is_some_and(|o| o != "root") {
            (*last).to_owned()
        } else {
            continue;
        };
        if !out.contains(&made) {
            out.push(made);
        }
    }
    out
}

/// The lines of root that name one of `owned` and do more than read. A line
/// that holds one of `but` is left out.
pub fn roots_in(lines: &[Vec<String>], owned: &[String], but: &[&str]) -> Vec<String> {
    let all = lines.iter().map(|l| plain(l));
    all.filter(|text| !but.iter().any(|b| text.contains(b)))
        .filter(|text| {
            roots(text).is_some_and(|guest| owned.iter().any(|f| reaches(text, &guest, f)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    /// Each way root can write there is told from what only reads, from what
    /// the user runs, and from root's own folders beside it.
    #[test]
    fn files_of_a_user_are_written_as_that_user() {
        let owned = ["/home/u".to_owned(), "/var/lib/svc".to_owned()];
        let found = |text: &str| !roots_in(&[line(text)], &owned, &[]).is_empty();
        for text in [
            "incus exec a -- sh -c cat > \"$t\" && mv -f \"$t\" \"$1\" put /home/u/.ssh/config u:u 0600",
            "incus exec a -- timeout --kill-after=30s 1710 chown -R u:u /home/u/x",
            "incus exec a -- chmod 0600 /home/u/x",
            "incus exec a -- mv -T /home/u/x /home/u/y",
            "incus exec a -- rm -rf -- /home/u/x",
            "incus exec a -- install -d -m 0700 -o u -g u /home/u/x",
            "incus exec a -- install -d -m 0700 -o u -g u /home/u/x /home/u",
            "incus exec a -- tee -- /home/u/.ssh/authorized_keys",
            "incus exec a -- chown -R root:root /var/lib",
            "incus exec a -- find / -xdev -type f -exec chmod ug-s {} +",
            "incus exec a -- find /var/lib/svc -delete",
            "incus exec a --cwd /home/u/tree -- ./install",
            "incus file push /tmp/x a/home/u/x --uid 1001 --gid 1001 --mode 0600",
            "incus file push --recursive /tmp/x a/var/lib/svc/",
            "incus file delete --force a/home/u/x",
            "bash -c set -o pipefail; tar -cf - x | incus 'exec' 'a' '--' 'tar' '-xf' '-' '-C' '/home/u/x'",
        ] {
            assert!(found(text), "not told: {text}");
        }
        for text in [
            "incus exec a --cwd / -- /usr/sbin/runuser -u u -- sh -c cat > \"$t\" put /home/u/x 0600",
            "bash -c exec incus 'exec' 'a' '--' '/usr/sbin/runuser' '-u' 'u' '--' 'tee' '/home/u/x' < '/tmp/x'",
            "incus exec a -- test -d /home/u/x",
            "incus exec a -- cat /home/u/x",
            "incus exec a -- sh -c for f; do if [ -e \"$f\" ]; then echo \"$f\"; fi; done sh /home/u/x",
            "incus exec a -- useradd --create-home --shell /bin/bash u",
            "incus exec a -- useradd --home-dir /var/lib/svc --no-create-home u",
            "incus exec a -- install -d -m 0700 -o u -g u /var/lib/svc",
            "incus exec a -- find / -xdev -path /var/lib/svc -prune -o -path /home/u -prune -o -type f -exec chmod ug-s {} +",
            "incus exec a -- rm -f -- /var/lib/svc.applied",
            "incus file push /tmp/x a/etc/x --uid 0 --gid 0 --mode 0600",
        ] {
            assert!(!found(text), "told by mistake: {text}");
        }
        let but = "rm -rf -- /home/u/x";
        let left = roots_in(&[line(&format!("incus exec a -- {but}"))], &owned, &[but]);
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn the_folders_of_the_users_are_those_that_root_made_for_them() {
        let lines = [
            "incus exec a -- useradd --create-home --shell /bin/bash u",
            "incus exec a -- install -d -m 0700 -o svc -g svc /var/lib/svc",
            "incus exec a -- install -d -m 0700 -o svc -g svc /var/lib/svc",
            "incus exec a -- install -d -m 0755 -o root -g svc /etc/svc",
            "incus exec a -- useradd --home-dir /var/lib/svc --no-create-home svc",
            "incus exec a -- /usr/sbin/runuser -u u -- install -d -m 0700 -- /home/u/x",
        ]
        .map(line);
        assert_eq!(users_folders(&lines), ["/home/u", "/var/lib/svc"]);
    }
}
