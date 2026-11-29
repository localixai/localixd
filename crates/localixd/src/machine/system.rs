//! What the system's own files and commands say, read as text the shell was handed: no read here,
//! so each is tested on given text.

/// The system as Node's `os.platform()` names it, from Rust's name for it.
#[must_use]
pub fn node_os(rust: &str) -> &str {
    match rust {
        "macos" => "darwin",
        "windows" => "win32",
        "illumos" | "solaris" => "sunos",
        other => other,
    }
}

/// The processor's architecture as Node's `os.arch()` names it, from Rust's name for it.
#[must_use]
pub fn node_arch(rust: &str) -> &str {
    match rust {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        "loongarch64" => "loong64",
        other => other,
    }
}

/// The longest system name kept, in `char`s.
const OS_NAME_CHARS: usize = 120;

/// The system's own name and version from its file: macOS `SystemVersion.plist`'s
/// `ProductName` and `ProductVersion`, Linux `/etc/os-release`'s `PRETTY_NAME`; trimmed, cut to
/// 120 characters, `None` when empty or on a system that keeps none.
#[must_use]
pub fn os_name(platform: &str, text: &str) -> Option<String> {
    let read = match platform {
        "darwin" => ["ProductName", "ProductVersion"]
            .iter()
            .filter_map(|key| plist_string(text, key))
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        "linux" => pretty_name(text).unwrap_or_default().to_owned(),
        _ => return None,
    };
    let kept: String = read.trim().chars().take(OS_NAME_CHARS).collect();
    (!kept.is_empty()).then_some(kept)
}

/// Where each system keeps its own name and version.
#[must_use]
pub fn os_name_file(platform: &str) -> Option<&'static str> {
    match platform {
        "darwin" => Some("/System/Library/CoreServices/SystemVersion.plist"),
        "linux" => Some("/etc/os-release"),
        _ => None,
    }
}

/// A plist's `<key>KEY</key>`, then white space, then `<string>VALUE</string>`: the first such
/// value (the pattern `/<key>KEY<\/key>\s*<string>([^<]*)<\/string>/`).
fn plist_string<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    let marker = format!("<key>{key}</key>");
    text.match_indices(&marker).find_map(|(at, _)| {
        let rest = text.get(at.checked_add(marker.len())?..)?;
        let rest = rest.trim_start_matches(super::name::is_space);
        let value = rest.strip_prefix("<string>")?;
        let end = value.find('<')?;
        value
            .get(end..)?
            .starts_with("</string>")
            .then(|| value.get(..end))?
    })
}

/// `/etc/os-release`'s `PRETTY_NAME`, its quotes off: the first line that is
/// `PRETTY_NAME=`, an optional `"`, no `"`, an optional `"` (the pattern
/// `/^PRETTY_NAME="?([^"\n]*)"?$/m`; a line's `\r` ends it, as `$` does there).
fn pretty_name(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix("PRETTY_NAME=")?;
        let rest = rest.strip_prefix('"').unwrap_or(rest);
        let end = rest.find('"').unwrap_or(rest.len());
        let after = rest.get(end..)?;
        matches!(after, "" | "\"").then(|| rest.get(..end))?
    })
}

/// `/etc/machine-info`'s `PRETTY_HOSTNAME`, what `hostnamectl --pretty` prints: double-quoted,
/// single-quoted or bare.
#[must_use]
pub fn pretty_hostname(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix("PRETTY_HOSTNAME=")?;
        Some(
            unquoted(rest, '"')
                .or_else(|| unquoted(rest, '\''))
                .unwrap_or(rest),
        )
    })
}

/// `rest` inside one pair of `quote`s with no other `quote` in it.
fn unquoted(rest: &str, quote: char) -> Option<&str> {
    let inner = rest.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(quote)).then_some(inner)
}

/// How many processors are online, from `/proc/stat`: a `cpuN` line each (what Node's
/// `os.cpus()` lists on Linux).
#[must_use]
pub fn online_cpus(proc_stat: &str) -> u64 {
    let lines = proc_stat.lines().filter(|line| {
        line.strip_prefix("cpu")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    u64::try_from(lines.count()).unwrap_or(u64::MAX)
}

/// The memory, in bytes, from `/proc/meminfo`'s `MemTotal:` in kB (Node's `os.totalmem()`).
#[must_use]
pub fn mem_total(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib: u64 = line.trim().trim_end_matches("kB").trim().parse().ok()?;
    kib.checked_mul(1024)
}

/// What `sysctl -n` printed for the keys [`SYSCTL_KEYS`] names, a line each in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sysctl {
    /// `kern.osrelease`: the kernel's release, as `uname -r`.
    pub kernel: Option<String>,
    /// `kern.hostname`: what `gethostname` answers.
    pub hostname: Option<String>,
    /// `hw.ncpu`: logical processors.
    pub cpus: Option<u64>,
    /// `hw.memsize` (macOS) or `hw.physmem` (the BSDs): bytes.
    pub memory: Option<u64>,
}

/// The keys asked of `sysctl -n` on `platform`, in the order [`sysctl`] reads them.
#[must_use]
pub fn sysctl_keys(platform: &str) -> [&'static str; 4] {
    let memory = if platform == "darwin" {
        "hw.memsize"
    } else {
        "hw.physmem"
    };
    ["kern.osrelease", "kern.hostname", "hw.ncpu", memory]
}

/// `sysctl -n`'s answer, read a line a key.
#[must_use]
pub fn sysctl(out: &str) -> Sysctl {
    let mut lines = out.lines().map(str::trim);
    let mut text = || {
        lines
            .next()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
    };
    let (kernel, hostname, cpus, memory) = (text(), text(), text(), text());
    Sysctl {
        kernel,
        hostname,
        cpus: cpus.and_then(|cpus| cpus.parse().ok()),
        memory: memory.and_then(|memory| memory.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLIST: &str = "<dict>\n\t<key>ProductBuildVersion</key>\n\t<string>25G5</string>\n\t\
        <key>ProductName</key>\n\t<string>macOS</string>\n\t<key>ProductVersion</key>\n\t\
        <string>26.1</string>\n</dict>";

    #[test]
    fn a_system_says_its_name_and_version_in_its_own_file() {
        assert_eq!(os_name("darwin", PLIST).as_deref(), Some("macOS 26.1"));
        let release = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\n";
        assert_eq!(
            os_name("linux", release).as_deref(),
            Some("Ubuntu 24.04.1 LTS")
        );
        assert_eq!(
            os_name("linux", "PRETTY_NAME=Arch\n").as_deref(),
            Some("Arch")
        );
        assert_eq!(os_name("linux", "PRETTY_NAME=\"a\"b\"\n"), None);
        assert_eq!(os_name("linux", "ID=x\n"), None);
        assert_eq!(
            os_name("darwin", "<key>ProductName</key><string></string>"),
            None
        );
        assert_eq!(os_name("freebsd", PLIST), None);
        let long = format!("PRETTY_NAME=\"  {}\"", "é".repeat(200));
        let kept = os_name("linux", &long).unwrap_or_default();
        assert_eq!(kept.chars().count(), 120);
    }

    #[test]
    fn rust_names_become_nodes() {
        assert_eq!(node_os("macos"), "darwin");
        assert_eq!(node_os("linux"), "linux");
        assert_eq!(node_arch("aarch64"), "arm64");
        assert_eq!(node_arch("x86_64"), "x64");
        assert_eq!(node_arch("riscv64"), "riscv64");
    }

    #[test]
    fn linux_says_its_processors_and_memory_in_proc() {
        let stat = "cpu  10 0 5\ncpu0 1 0 2\ncpu1 3 0 1\ncpufreq x\nintr 5\n";
        assert_eq!(online_cpus(stat), 2);
        let meminfo = "MemFree:  12 kB\nMemTotal:       16314208 kB\n";
        assert_eq!(mem_total(meminfo), Some(16_314_208 * 1024));
        assert_eq!(mem_total("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn sysctl_answers_a_line_a_key() {
        let read = sysctl("25.1.0\nstudio.local\n12\n34359738368\n");
        assert_eq!(read.kernel.as_deref(), Some("25.1.0"));
        assert_eq!(read.hostname.as_deref(), Some("studio.local"));
        assert_eq!((read.cpus, read.memory), (Some(12), Some(34_359_738_368)));
        assert_eq!(sysctl(""), Sysctl::default());
        assert_eq!(sysctl_keys("darwin")[3], "hw.memsize");
        assert_eq!(sysctl_keys("freebsd")[3], "hw.physmem");
    }
}
