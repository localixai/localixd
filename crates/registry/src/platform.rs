//! The registry's name for a machine: its system, its processor and, on Linux, its C library. A
//! build for glibc may not run on musl, so a musl machine is named apart and never falls back to
//! the plain Linux target. The shell gives what it knows of the machine (the system and processor
//! as Rust names them, the names in `/lib`); this decides.

use crate::entry::Platform;

/// The platform of a system and processor as Rust names them (its constants `OS` and
/// `ARCH`), musl or not; none for one the registry has no builds for.
#[must_use]
pub fn platform_of(os: &str, arch: &str, musl: bool) -> Option<Platform> {
    let arm = match arch {
        "aarch64" => true,
        "x86_64" => false,
        _ => return None,
    };
    let platform = match (os, arm, musl) {
        ("macos", true, _) => Platform::DarwinAarch64,
        ("macos", false, _) => Platform::DarwinX86_64,
        ("windows", true, _) => Platform::WindowsAarch64,
        ("windows", false, _) => Platform::WindowsX86_64,
        ("linux", true, false) => Platform::LinuxAarch64,
        ("linux", true, true) => Platform::LinuxAarch64Musl,
        ("linux", false, false) => Platform::LinuxX86_64,
        ("linux", false, true) => Platform::LinuxX86_64Musl,
        _ => return None,
    };
    Some(platform)
}

/// Whether a machine's C library is musl, from the names in its `/lib`: its loader is
/// `ld-musl-*` there. An unreadable `/lib` is an empty listing: not musl.
#[must_use]
pub fn has_musl_loader<S: AsRef<str>>(lib: &[S]) -> bool {
    lib.iter().any(|name| name.as_ref().starts_with("ld-musl-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_named_as_the_registry_names_it() {
        assert_eq!(
            platform_of("macos", "aarch64", false),
            Some(Platform::DarwinAarch64)
        );
        assert_eq!(
            platform_of("macos", "x86_64", false),
            Some(Platform::DarwinX86_64)
        );
        assert_eq!(
            platform_of("linux", "aarch64", false),
            Some(Platform::LinuxAarch64)
        );
        assert_eq!(
            platform_of("linux", "aarch64", true),
            Some(Platform::LinuxAarch64Musl)
        );
        assert_eq!(
            platform_of("linux", "x86_64", true),
            Some(Platform::LinuxX86_64Musl)
        );
        assert_eq!(
            platform_of("windows", "x86_64", false),
            Some(Platform::WindowsX86_64)
        );
        assert_eq!(platform_of("freebsd", "x86_64", false), None);
        assert_eq!(platform_of("linux", "x86", false), None);
    }

    #[test]
    fn is_musl_when_its_loader_is_in_lib() {
        assert!(has_musl_loader(&["ld-musl-x86_64.so.1", "libc.so"]));
        assert!(!has_musl_loader(&["ld-linux-x86-64.so.2"]));
        assert!(!has_musl_loader::<&str>(&[]));
    }
}
