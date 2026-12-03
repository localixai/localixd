//! The machine report: the machine's facts the link's dial carries in the `localix-machine`
//! header, as JSON in base64url without padding, checked first as the service checks them, so a
//! report the service would refuse is never sent. The bytes are held to recorded headers for the
//! same facts (V4, the tests below): they are the contract with the service.

/// The header the link's dial carries the facts in; streams carry none.
pub const LINK_MACHINE_HEADER: &str = "localix-machine";

/// The longest such header the service reads.
pub const LINK_MACHINE_HEADER_MAX: usize = 8192;

/// Why facts are not a report.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// A fact is empty (after trimming, for those trimmed) or longer than its bound, in UTF-16
    /// code units as zod counts.
    #[error("the machine's {field} is {length} characters, not 1 to {most}")]
    Field {
        /// `name`, `hostname`, `version` or `home`.
        field: &'static str,
        /// Its length.
        length: usize,
        /// Its bound.
        most: usize,
    },
    /// The header would be longer than [`LINK_MACHINE_HEADER_MAX`].
    #[error("the machine report is too long")]
    TooLong,
    /// The facts could not be written as JSON (never for strings; kept for its cause).
    #[error("the machine report could not be written")]
    Json(#[from] serde_json::Error),
}

/// The machine's facts, checked: its name as a person would say it, its network host name, the
/// daemon's version, and the home folder of the account it runs as (what `~` means).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReportFacts {
    name: String,
    hostname: String,
    version: String,
    home: String,
}

/// Whitespace as JavaScript's `String.prototype.trim` removes it (`WhiteSpace` and
/// `LineTerminator`), which differs from Rust's: U+FEFF is trimmed, U+0085 is not.
fn js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// `text`, trimmed when `trim`, if its length in UTF-16 code units is 1 to `most`.
fn fact(field: &'static str, text: &str, trim: bool, most: usize) -> Result<String, ReportError> {
    let text = if trim {
        text.trim_matches(js_space)
    } else {
        text
    };
    let length = text.encode_utf16().count();
    if (1..=most).contains(&length) {
        Ok(text.to_owned())
    } else {
        Err(ReportError::Field {
            field,
            length,
            most,
        })
    }
}

impl ReportFacts {
    /// The facts as `machineFactsSchema` parses them: name, host name and version trimmed and 1
    /// to 255, 255 and 64 long; the home as it is, 1 to 4096.
    ///
    /// # Errors
    ///
    /// [`ReportError::Field`] for the first fact out of its bounds.
    pub fn new(name: &str, hostname: &str, version: &str, home: &str) -> Result<Self, ReportError> {
        Ok(Self {
            name: fact("name", name, true, 255)?,
            hostname: fact("hostname", hostname, true, 255)?,
            version: fact("version", version, true, 64)?,
            home: fact("home", home, false, 4096)?,
        })
    }

    /// The header's value: the facts as JSON (`name`, `hostname`, `version`, `home`, in that
    /// order, escaped as `JSON.stringify` escapes), UTF-8, base64url without padding.
    ///
    /// # Errors
    ///
    /// [`ReportError::TooLong`] past [`LINK_MACHINE_HEADER_MAX`] characters.
    pub fn header(&self) -> Result<String, ReportError> {
        let json = serde_json::to_string(self)?;
        let value = base64url(json.as_bytes());
        if value.len() > LINK_MACHINE_HEADER_MAX {
            return Err(ReportError::TooLong);
        }
        Ok(value)
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url (RFC 4648 section 5) without padding.
#[must_use]
pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let at = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let triple = (at(0) << 16) | (at(1) << 8) | at(2);
        for slot in 0..=chunk.len() {
            let index = (triple >> (18 - 6 * slot)) & 0x3f;
            let digit = ALPHABET
                .get(usize::try_from(index).unwrap_or(0))
                .copied()
                .unwrap_or(b'A');
            out.push(char::from(digit));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Headers recorded for these facts, 2026-11-28: the bytes the service reads.
    #[test]
    fn the_header_is_the_recorded_one_byte_for_byte() {
        let cases = [
            (
                ["Workshop Mac", "workshop.local", "0.4.2", "/Users/ana"],
                "eyJuYW1lIjoiU3R1ZGlvIE1hYyIsImhvc3RuYW1lIjoic3R1ZGlvLmxvY2FsIiwidmVyc2lvbiI6IjAuNC4yIiwiaG9tZSI6Ii9Vc2Vycy9hbmEifQ",
            ),
            (
                [
                    "  Café \u{a0}",
                    "\u{feff}host\t",
                    " 1.0.0-beta.1 ",
                    "/home/r\u{e9} \"q\"\\\n\u{1}\u{2028}",
                ],
                "eyJuYW1lIjoiQ2Fmw6kiLCJob3N0bmFtZSI6Imhvc3QiLCJ2ZXJzaW9uIjoiMS4wLjAtYmV0YS4xIiwiaG9tZSI6Ii9ob21lL3LDqSBcInFcIlxcXG5cdTAwMDHigKgifQ",
            ),
            (
                ["日本語のマシン", "h", "v", " /x "],
                "eyJuYW1lIjoi5pel5pys6Kqe44Gu44Oe44K344OzIiwiaG9zdG5hbWUiOiJoIiwidmVyc2lvbiI6InYiLCJob21lIjoiIC94ICJ9",
            ),
            (
                ["\u{85}", "\u{1f600}", "c", "\u{7f}"],
                "eyJuYW1lIjoiwoUiLCJob3N0bmFtZSI6IvCfmIAiLCJ2ZXJzaW9uIjoiYyIsImhvbWUiOiJ_In0",
            ),
        ];
        for ([name, hostname, version, home], expected) in cases {
            let facts = ReportFacts::new(name, hostname, version, home).unwrap();
            assert_eq!(facts.header().unwrap(), expected);
        }
    }

    #[test]
    fn facts_out_of_bounds_are_refused() {
        assert!(matches!(
            ReportFacts::new("\u{3000}\u{2029}", "b", "c", "x"),
            Err(ReportError::Field { field: "name", .. })
        ));
        assert!(ReportFacts::new("a", "b", "c", &"x".repeat(4097)).is_err());
        assert!(ReportFacts::new("a", "b", &"v".repeat(65), "x").is_err());
        assert!(ReportFacts::new("a", "b", "c", "").is_err());
        // 3000 × "é" is 8068 characters; 4096 × "é" is too long.
        let fits = ReportFacts::new("a", "b", "c", &"é".repeat(3000)).unwrap();
        assert_eq!(fits.header().unwrap().len(), 8068);
        let long = ReportFacts::new("a", "b", "c", &"é".repeat(4096)).unwrap();
        assert!(matches!(long.header(), Err(ReportError::TooLong)));
    }

    #[test]
    fn base64url_has_no_padding() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }
}
