//! industry-fleet, on the laptop. So far: `init-keys`.

use std::path::PathBuf;
use std::process::ExitCode;

use fleet::keys::{self, Made};

const USAGE: &str = "usage: industry-fleet init-keys <industry>

  init-keys <industry>   make the industry's approval key when it has none,
                         under $XDG_CONFIG_HOME/industry-fleet/keys (or
                         ~/.config/industry-fleet/keys), readable by you only";

fn config() -> Result<PathBuf, String> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|h| h.join(".config")))
        .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set to an absolute path".to_owned())
}

fn init_keys(industry: &str) -> Result<Made, String> {
    let dir = keys::dir(&config()?);
    let here = std::env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
    keys::init(&dir, industry, keys::repository(&here).as_deref())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["init-keys", industry] => match init_keys(industry) {
            Ok(Made::Made(p)) => {
                println!("made {}", p.display());
                ExitCode::SUCCESS
            }
            Ok(Made::Kept(p)) => {
                println!("kept {}", p.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("industry-fleet: {e}");
                ExitCode::from(1)
            }
        },
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
