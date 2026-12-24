//! The port's names and paths. Each is checked when it is built and refuses
//! what it cannot hold, so nothing past the port checks a name or a path
//! again.

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

use settings::view::annex::{Plant, Spec};

/// Why a value was refused when it was built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    what: &'static str,
    value: String,
    rule: &'static str,
}

impl Invalid {
    pub(super) fn new(what: &'static str, value: &str, rule: &'static str) -> Invalid {
        Invalid {
            what,
            value: value.chars().take(80).collect(),
            rule,
        }
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}: {}", self.what, self.value, self.rule)
    }
}

impl std::error::Error for Invalid {}

pub(super) fn no_nul(what: &'static str, s: &str) -> Result<(), Invalid> {
    if s.contains('\0') {
        return Err(Invalid::new(what, s, "holds a NUL"));
    }
    Ok(())
}

/// A machine's name: `[a-z0-9-]`, 1 to 63 characters, starting with a
/// letter. A factory's machine is named after its project.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MachineName(String);

impl MachineName {
    pub fn new(name: &str) -> Result<MachineName, Invalid> {
        let ok = (1..=63).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok {
            return Err(Invalid::new(
                "a machine name",
                name,
                "is not [a-z0-9-], 1 to 63 characters, starting with a letter",
            ));
        }
        Ok(MachineName(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A service container, named by the module that owns it: the workshop's,
/// Obeya's, and one for each annex the settings register (#3224). 2.0 has no
/// concierge and 2.1 no ticket wizard, so the port names neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    Workshop,
    Obeya,
    Annex(RegisteredAnnex),
}

/// The name of an annex the settings register, made by [`Service::annex`]
/// from an entry of the registry, or by [`Service::launched_for`] from the
/// mark on a container that was launched for one. The settings check the
/// name, and refuse one that a factory has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegisteredAnnex(&'static str);

impl Service {
    const ALL: [Service; 2] = [Service::Workshop, Service::Obeya];

    /// The container of the registry's entry `spec`: Obeya's own, and for one
    /// the settings register the container of its name. None for an entry of
    /// neither kind, and for the workshop's name, which is no annex's.
    pub fn annex(spec: &Spec) -> Option<Service> {
        match (Service::named(spec.name), spec.plant) {
            (Some(Service::Obeya), Plant::Obeya) => Some(Service::Obeya),
            (None, Plant::Own) => Some(Service::Annex(RegisteredAnnex(spec.name))),
            _ => None,
        }
    }

    /// The container `name` that carries `mark`, when it is one that was
    /// launched for an annex: its own name is its mark. The settings need not
    /// have the annex any more. None for one of industry's own names.
    pub(crate) fn launched_for(name: &str, mark: &str) -> Option<Service> {
        if name != mark || Service::named(name).is_some() || MachineName::new(name).is_err() {
            return None;
        }
        // A command asks this once or twice in its life, of a few names.
        let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
        Some(Service::Annex(RegisteredAnnex(kept)))
    }

    /// The service whose container is named `name`, of the two industry's code
    /// names. An annex the settings register is not found here: ask
    /// [`Service::annex`] with its entry.
    pub fn named(name: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::Workshop => settings::WORKSHOP_CONTAINER,
            Service::Obeya => settings::view::annex::NAME,
            Service::Annex(name) => name.0,
        }
    }
}

/// A machine the port acts on: a factory's, or a service container. The host
/// has one machine of a name, so two of one name are equal, as the host takes
/// them. The fake and the tests compare them.
#[derive(Clone, Debug)]
pub enum Target {
    Factory(MachineName),
    Service(Service),
}

impl PartialEq for Target {
    fn eq(&self, other: &Target) -> bool {
        self.name() == other.name()
    }
}

impl Eq for Target {}

impl PartialOrd for Target {
    fn partial_cmp(&self, other: &Target) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Target {
    fn cmp(&self, other: &Target) -> Ordering {
        self.name().cmp(other.name())
    }
}

impl Target {
    /// The machine named `name`: a service industry's code names, or else a
    /// factory's. The container of an annex the settings register reads as a
    /// factory's here, since a name alone does not say more; it is the same
    /// machine, and the port acts on it by its name. So the kind is no way to
    /// tell a factory from an annex. A factory named as a service would be
    /// taken for its container: the settings refuse Obeya's name always, and
    /// the workshop's where there is one.
    pub fn of(name: &str) -> Result<Target, Invalid> {
        match Service::named(name) {
            Some(s) => Ok(Target::Service(s)),
            None => MachineName::new(name).map(Target::Factory),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Target::Factory(m) => m.as_str(),
            Target::Service(s) => s.name(),
        }
    }
}

/// An absolute path in a machine, with no NUL and no `..`. A trailing `/`
/// names a directory to push into.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuestPath(String);

impl GuestPath {
    pub fn new(path: &str) -> Result<GuestPath, Invalid> {
        no_nul("a guest path", path)?;
        if !path.starts_with('/') {
            return Err(Invalid::new("a guest path", path, "is not absolute"));
        }
        if path.split('/').any(|p| p == "..") {
            return Err(Invalid::new("a guest path", path, "holds .."));
        }
        if path.contains(['\n', '\r']) {
            return Err(Invalid::new("a guest path", path, "holds a line break"));
        }
        Ok(GuestPath(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An absolute path on the host, in UTF-8, with no NUL: never read as a
/// flag on a command line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostPath(PathBuf);

impl HostPath {
    pub fn new(path: &Path) -> Result<HostPath, Invalid> {
        let Some(text) = path.to_str() else {
            return Err(Invalid::new(
                "a host path",
                &path.display().to_string(),
                "is not UTF-8",
            ));
        };
        no_nul("a host path", text)?;
        if !path.is_absolute() {
            return Err(Invalid::new("a host path", text, "is not absolute"));
        }
        if text.contains(['\n', '\r']) {
            return Err(Invalid::new("a host path", text, "holds a line break"));
        }
        Ok(HostPath(path.to_path_buf()))
    }

    /// The path as text: it is UTF-8.
    pub fn as_str(&self) -> &str {
        self.0.to_str().unwrap_or_default()
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// A user's login in a machine: `[a-z_][a-z0-9_-]*`, at most 32 characters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserName(String);

impl UserName {
    pub fn new(name: &str) -> Result<UserName, Invalid> {
        let ok = (1..=32).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if !ok {
            return Err(Invalid::new(
                "a user name",
                name,
                "is not [a-z_][a-z0-9_-]*, at most 32 characters",
            ));
        }
        Ok(UserName(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of a variable set for a run: `[A-Z_][A-Z0-9_]*`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnvName(String);

impl EnvName {
    pub fn new(name: &str) -> Result<EnvName, Invalid> {
        let ok = !name.is_empty()
            && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            return Err(Invalid::new(
                "a variable name",
                name,
                "is not [A-Z_][A-Z0-9_]*",
            ));
        }
        Ok(EnvName(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A program's name in `/usr/local/bin`: one plain word of
/// `[A-Za-z0-9._-]`, not starting with `.` or `-`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProgramName(String);

impl ProgramName {
    pub fn new(name: &str) -> Result<ProgramName, Invalid> {
        let ok = (1..=64).contains(&name.len())
            && !name.starts_with(['.', '-'])
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !ok {
            return Err(Invalid::new(
                "a program name",
                name,
                "is not one plain word of [A-Za-z0-9._-]",
            ));
        }
        Ok(ProgramName(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The image a machine is launched from: no space, not starting with `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image(String);

impl Image {
    pub fn new(image: &str) -> Result<Image, Invalid> {
        let ok = !image.is_empty()
            && !image.starts_with('-')
            && !image.chars().any(|c| c.is_whitespace() || c == '\0');
        if !ok {
            return Err(Invalid::new(
                "an image",
                image,
                "is empty, starts with - or holds a space",
            ));
        }
        Ok(Image(image.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The suffix the factories' names end in: lowercase DNS labels joined by
/// dots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameSuffix(String);

/// Whether `name` is lowercase DNS labels joined by dots.
fn dns_labels(name: &str) -> bool {
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    name.len() <= 253 && name.split('.').all(label)
}

impl NameSuffix {
    pub fn new(suffix: &str) -> Result<NameSuffix, Invalid> {
        if !dns_labels(suffix) {
            return Err(Invalid::new(
                "a name suffix",
                suffix,
                "is not lowercase DNS labels joined by dots",
            ));
        }
        Ok(NameSuffix(suffix.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of a host outside, which a machine is asked to reach: lowercase
/// DNS labels joined by dots, so it is one plain word of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostName(String);

impl HostName {
    pub fn new(name: &str) -> Result<HostName, Invalid> {
        if !dns_labels(name) {
            return Err(Invalid::new(
                "a host's name",
                name,
                "is not lowercase DNS labels joined by dots",
            ));
        }
        Ok(HostName(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
