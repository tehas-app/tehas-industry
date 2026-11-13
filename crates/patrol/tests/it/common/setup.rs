//! A scan's world: a clone, a synced copy, a stand-in scanner and a
//! stand-in for sudo and the sandbox, which keeps how it was called and
//! runs what it is given with the environment the sandbox gives.

use std::path::{Path, PathBuf};
use std::process::Command;

use patrol::Binary;
use patrol::sandbox::{self, Sandbox};
use patrol::scan::Options;
use testing::TestDir;

use super::{NOW, synced};

pub const OUTPUT: &str = include_str!("../../fixtures/osv-scanner-output.json");

/// sudo and the sandbox: it keeps its arguments and environment, then runs
/// the program with PATH (after the --path folder), HOME and TMPDIR in a
/// scratch folder beside it, and the variables given with --env. With a
/// file `netns` beside it, it runs the program in a network namespace of
/// its own, as the real sandbox does.
const SANDBOX: &str = r#"#!/bin/sh
d=$(dirname "$0")
mkdir -p "$d/kept" "$d/scratch/home" "$d/scratch/tmp"
printf '%s\n' "$@" > "$d/kept/sudo"
{ printf '%s\n' "$@"; echo =====; } >> "$d/kept/sudo-all"
tr '\0' '\n' < /proc/$$/environ | grep -v '^PWD=\|^OLDPWD=\|^SHLVL=\|^_=' > "$d/kept/sudo-env"
[ "$1" = -n ] && [ "$3" = sandbox ] || { echo "sandbox: called as $*" >&2; exit 125; }
shift 3
vars=""
path=/usr/bin:/bin
while :; do
  case "$1" in
    --env) vars="$vars $2"; shift 2 ;;
    --path) path="$2:$path"; shift 2 ;;
    *) break ;;
  esac
done
[ "$1" = -- ] || { echo "sandbox: no --" >&2; exit 125; }
shift
net=""
[ -e "$d/netns" ] && net="unshare -rn"
exec $net env -i PATH="$path" HOME="$d/scratch/home" TMPDIR="$d/scratch/tmp" $vars "$@"
"#;

pub struct Setup {
    pub dir: TestDir,
    pub clone: PathBuf,
    pub scanner: PathBuf,
}

impl Setup {
    pub fn new() -> Setup {
        let dir = TestDir::new("patrol-scan");
        let clone = dir.join("clone");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q", "-b", "main"]);
        synced(&dir.join("patrol"), NOW - 3600);
        testing::write_exe(&dir.join("sandbox"), SANDBOX);
        let scanner = dir.join("patrol/bin/osv-scanner");
        let s = Setup {
            dir,
            clone,
            scanner,
        };
        s.scanner_prints(OUTPUT);
        s
    }

    /// The stand-in scanner prints `json`, `@SRC@` replaced by the folder
    /// the scan checked the target out in, and exits 1.
    pub fn scanner_prints(&self, json: &str) {
        self.scanner_says(&format!(
            "cat <<'JSON' | sed \"s#@SRC@#$src#g\"\n{json}\nJSON\nexit 1"
        ));
    }

    /// The stand-in scanner: it keeps its environment and arguments as it
    /// got them, then runs `body`, with `$src` the folder the scan checked
    /// the target out in.
    pub fn scanner_says(&self, body: &str) {
        let kept = self.dir.join("kept");
        let work = self.dir.join("patrol/work");
        testing::write_exe(
            &self.scanner,
            &format!(
                "#!/bin/sh\nsrc=$(ls -d {w}/scan-*/src | head -n 1)\nmkdir -p {k}\ntr '\\0' '\\n' < /proc/$$/environ > {k}/env\nprintf '%s\\n' \"$@\" > {k}/args\n{body}\n",
                k = kept.display(),
                w = work.display()
            ),
        );
    }

    pub fn commit(&self, files: &[(&str, &str)], tag: Option<&str>) {
        for (p, text) in files {
            let at = self.clone.join(p);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        git(&self.clone, &["add", "-A"]);
        git(
            &self.clone,
            &["commit", "-q", "--allow-empty", "-m", "change"],
        );
        if let Some(t) = tag {
            git(&self.clone, &["tag", t]);
        }
    }

    pub fn options(&self) -> Options {
        Options {
            dir: self.dir.join("patrol"),
            scanner: Binary {
                path: self.scanner.clone(),
                sha256: patrol::sha256_file(&self.scanner).unwrap(),
            },
            sandbox: Sandbox {
                sudo: self.dir.join("sandbox"),
                program: PathBuf::from(sandbox::PROGRAM),
            },
            now: NOW,
            toolchain: None,
        }
    }

    pub fn ran(&self) -> bool {
        self.dir.join("kept/args").exists()
    }

    pub fn kept(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("kept").join(name)).unwrap_or_default()
    }

    /// Each call of the stand-in sudo, its arguments.
    pub fn sudo_calls(&self) -> Vec<Vec<String>> {
        self.kept("sudo-all")
            .split("=====\n")
            .filter(|c| !c.is_empty())
            .map(|c| c.lines().map(str::to_owned).collect())
            .collect()
    }
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=tehas",
            "-c",
            "user.email=tehas@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
