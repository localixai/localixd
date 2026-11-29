//! Archives for the install tests, written byte by byte (the Bun daemon's `test-tar.ts`): a ustar
//! tar of any members, names that climb out and links of every kind included, gzipped by the
//! system's `gzip`; and the SHA-256 a registry would pin for it.

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};

use sha2::{Digest as _, Sha256};

/// One member of an archive.
pub(crate) enum Member {
    Dir(&'static str),
    File(String, &'static str, u32),
    Link(String, String),
    Hard(String, String),
}

fn field(header: &mut [u8], at: usize, len: usize, value: &[u8]) {
    let end = value.len().min(len);
    header[at..at + end].copy_from_slice(&value[..end]);
}

fn octal(header: &mut [u8], at: usize, len: usize, value: u64) {
    let text = format!("{value:0width$o}\0", width = len - 1);
    field(header, at, len, text.as_bytes());
}

fn header(name: &str, kind: u8, size: u64, mode: u32, link: &str) -> [u8; 512] {
    let mut header = [0u8; 512];
    field(&mut header, 0, 100, name.as_bytes());
    octal(&mut header, 100, 8, u64::from(mode));
    octal(&mut header, 108, 8, 0);
    octal(&mut header, 116, 8, 0);
    octal(&mut header, 124, 12, size);
    octal(&mut header, 136, 12, 0);
    header[148..156].copy_from_slice(b"        ");
    header[156] = kind;
    field(&mut header, 157, 100, link.as_bytes());
    field(&mut header, 257, 6, b"ustar\0");
    field(&mut header, 263, 2, b"00");
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    let check = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(check.as_bytes());
    header
}

/// A gzipped tar of `members`.
pub(crate) fn tar_gz(members: &[Member]) -> Vec<u8> {
    let mut tar = Vec::new();
    for member in members {
        match member {
            Member::Dir(name) => tar.extend_from_slice(&header(name, b'5', 0, 0o755, "")),
            Member::File(name, content, mode) => {
                tar.extend_from_slice(&header(name, b'0', content.len() as u64, *mode, ""));
                tar.extend_from_slice(content.as_bytes());
                tar.resize(tar.len().div_ceil(512) * 512, 0);
            }
            Member::Link(name, to) => tar.extend_from_slice(&header(name, b'2', 0, 0o777, to)),
            Member::Hard(name, to) => tar.extend_from_slice(&header(name, b'1', 0, 0o644, to)),
        }
    }
    tar.resize(tar.len() + 1024, 0);
    let mut gzip = Command::new("gzip")
        .args(["-n", "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    gzip.stdin.take().unwrap().write_all(&tar).unwrap();
    gzip.wait_with_output().unwrap().stdout
}

/// The SHA-256 of `bytes` in hexadecimal.
pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}
