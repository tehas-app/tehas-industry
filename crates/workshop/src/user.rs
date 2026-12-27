//! The system's users, by name. Every lookup by name asks [`user_named`], so
//! that a name nobody has is the same answer on every machine.

use nix::Result;
use nix::errno::Errno;
use nix::unistd::User;

/// The user called `name`, or none where the system knows no such user. Err:
/// the lookup itself failed, and nothing is known of the name.
pub fn user_named(name: &str) -> Result<Option<User>> {
    or_none(User::from_name(name))
}

/// `answer` with `ENOENT` as no user. `getpwnam_r(3)` lets a system say "not
/// found" with an error, and glibc says it with this one where the last
/// service of the `passwd` line in `/etc/nsswitch.conf` is not there to ask.
/// The page allows others too, such as `EPERM`, but they can be a real
/// failure, so they stay errors.
fn or_none(answer: Result<Option<User>>) -> Result<Option<User>> {
    match answer {
        Err(Errno::ENOENT) => Ok(None),
        other => other,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What [`user_named`] says where the system's lookup answers `errno`.
    pub(crate) fn where_the_lookup_says(errno: Errno) -> Result<Option<User>> {
        or_none(Err(errno))
    }

    #[test]
    fn enoent_alone_is_no_such_user() {
        assert_eq!(where_the_lookup_says(Errno::ENOENT), Ok(None));
        for e in [Errno::ESRCH, Errno::EPERM, Errno::EBADF, Errno::EIO] {
            assert_eq!(where_the_lookup_says(e), Err(e));
        }
    }

    #[test]
    fn a_user_and_none_stay_as_they_are() {
        let root = User::from_uid(nix::unistd::ROOT).unwrap();
        assert!(root.is_some());
        assert_eq!(or_none(Ok(root.clone())), Ok(root));
        assert_eq!(or_none(Ok(None)), Ok(None));
    }
}
