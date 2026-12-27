//! Resolving paths through Windows reparse points when `canonicalize` is blocked.
//!
//! Windows 11 with Redirection Guard (Administrator Protection) rejects
//! traversing a user-owned junction with `ERROR_UNTRUSTED_MOUNT_POINT` (448).
//! `read_link` opens the reparse point without traversing it, so following a
//! bounded chain of links and canonicalizing each target resolves the path
//! without weakening the boundary check.

use std::path::{Path, PathBuf};

/// How many reparse points one path may cross before giving up.
const MAX_REPARSE_HOPS: usize = 8;

#[cfg(windows)]
const ERROR_UNTRUSTED_MOUNT_POINT: i32 = 448;

/// Resolves `path` to its canonical target.
pub(crate) fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    resolve_with(
        path,
        |value| std::fs::canonicalize(value),
        |value| std::fs::read_link(value),
        is_untrusted_mount_point,
    )
}

/// True for a file inside a Snap mount: `/snap/...`, `/var/lib/snapd/snap/...`
/// or the same path reached through `\\wsl.localhost\<distro>\snap\...`.
///
/// Snap mounts are read-only, so discovery may list them for diagnostics while
/// an in-place patch must fail with a clear message instead of a raw write
/// error. A user directory that merely contains `snap` is not matched.
pub(crate) fn readonly_snap(path: &Path) -> bool {
    let names: Vec<&str> = path
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    names.first() == Some(&"snap")
        || names
            .windows(4)
            .any(|window| window == ["var", "lib", "snapd", "snap"])
        || (names.first() == Some(&"wsl.localhost") && names.get(2) == Some(&"snap"))
}

/// Refuses an in-place patch of a read-only Snap mount with a clear message.
pub(crate) fn reject_readonly_snap(path: &Path) -> Result<(), String> {
    if readonly_snap(path) {
        return Err(format!(
            "{} is a read-only Snap install; chai cannot patch it in place",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn is_untrusted_mount_point(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_UNTRUSTED_MOUNT_POINT)
}

#[cfg(not(windows))]
fn is_untrusted_mount_point(_error: &std::io::Error) -> bool {
    false
}

fn resolve_with<C, R, U>(
    path: &Path,
    canonicalize: C,
    read_link: R,
    untrusted: U,
) -> std::io::Result<PathBuf>
where
    C: Fn(&Path) -> std::io::Result<PathBuf>,
    R: Fn(&Path) -> std::io::Result<PathBuf>,
    U: Fn(&std::io::Error) -> bool,
{
    let first_error = match canonicalize(path) {
        Ok(resolved) => return Ok(resolved),
        Err(error) => error,
    };
    if !untrusted(&first_error) {
        return Err(first_error);
    }
    let mut current = path.to_path_buf();
    for _ in 0..MAX_REPARSE_HOPS {
        let target = read_link(&current)?;
        current = if target.is_relative() {
            match current.parent() {
                Some(parent) => parent.join(&target),
                None => target,
            }
        } else {
            target
        };
        match canonicalize(&current) {
            Ok(resolved) => return Ok(resolved),
            Err(error) if untrusted(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Err(first_error)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{Error, ErrorKind};

    use super::*;

    fn blocked() -> Error {
        Error::new(ErrorKind::PermissionDenied, "untrusted mount point")
    }

    #[test]
    fn snap_mounts_are_recognized_but_user_folders_are_not() {
        assert!(readonly_snap(Path::new(
            "/snap/antigravity/current/resources/app.asar"
        )));
        assert!(readonly_snap(Path::new(
            "/var/lib/snapd/snap/antigravity/current/resources/bin/language_server"
        )));
        #[cfg(windows)]
        assert!(readonly_snap(Path::new(
            r"\\wsl.localhost\Ubuntu\snap\antigravity\current\resources\app.asar"
        )));
        assert!(!readonly_snap(Path::new(
            "/opt/antigravity/resources/app.asar"
        )));
        assert!(!readonly_snap(Path::new(
            "/home/user/snap/antigravity/current/resources/app.asar"
        )));
        assert!(!readonly_snap(Path::new(
            "/home/user/projects/snap/README.md"
        )));
        assert!(reject_readonly_snap(Path::new("/snap/antigravity/current")).is_err());
        assert!(reject_readonly_snap(Path::new("/opt/antigravity")).is_ok());
    }

    #[test]
    fn a_normal_path_returns_the_canonical_result() {
        let resolved = resolve_with(
            Path::new("/a"),
            |path| Ok(path.join("real")),
            |_| Err(Error::new(ErrorKind::NotFound, "no link")),
            |_| true,
        )
        .expect("canonical path");
        assert_eq!(resolved, Path::new("/a/real"));
    }

    #[test]
    fn a_non_mount_error_is_returned_unchanged() {
        let error = resolve_with(
            Path::new("/a"),
            |_| Err(Error::new(ErrorKind::NotFound, "missing")),
            |_| panic!("read_link must not run"),
            |error| error.kind() == ErrorKind::PermissionDenied,
        )
        .expect_err("missing path");
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn a_junction_chain_is_followed_through_read_link() {
        let reads = RefCell::new(Vec::new());
        let resolved = resolve_with(
            Path::new("/a/link"),
            |path| {
                if path == Path::new("/b/next") || path == Path::new("/a/link") {
                    Err(blocked())
                } else if path == Path::new("/b/target") {
                    Ok(PathBuf::from("/real/target"))
                } else {
                    Err(Error::new(ErrorKind::NotFound, "unexpected"))
                }
            },
            |path| {
                reads.borrow_mut().push(path.to_path_buf());
                if path == Path::new("/a/link") {
                    Ok(PathBuf::from("/b/next"))
                } else {
                    Ok(PathBuf::from("target"))
                }
            },
            |error| error.kind() == ErrorKind::PermissionDenied,
        )
        .expect("resolved through links");
        assert_eq!(resolved, Path::new("/real/target"));
        assert_eq!(
            reads.into_inner(),
            vec![PathBuf::from("/a/link"), PathBuf::from("/b/next")]
        );
    }

    #[test]
    fn a_link_cycle_stops_at_the_hop_limit() {
        let reads = RefCell::new(0_usize);
        let error = resolve_with(
            Path::new("/loop"),
            |_| Err(blocked()),
            |_| {
                *reads.borrow_mut() += 1;
                Ok(PathBuf::from("/loop"))
            },
            |error| error.kind() == ErrorKind::PermissionDenied,
        )
        .expect_err("cycle must not resolve");
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert_eq!(*reads.borrow(), MAX_REPARSE_HOPS);
    }

    #[test]
    fn a_relative_link_is_resolved_against_its_parent() {
        let reads = RefCell::new(Vec::new());
        let resolved = resolve_with(
            Path::new("/a/link"),
            |path| {
                if path == Path::new("/a/link") {
                    Err(blocked())
                } else {
                    Ok(path.to_path_buf())
                }
            },
            |path| {
                reads.borrow_mut().push(path.to_path_buf());
                Ok(PathBuf::from("next"))
            },
            |error| error.kind() == ErrorKind::PermissionDenied,
        )
        .expect("relative link");
        assert_eq!(resolved, Path::new("/a/next"));
        assert_eq!(reads.into_inner(), vec![PathBuf::from("/a/link")]);
    }
}
