//! What one frame became ([`Step`]), and what a translation could not carry ([`Loss`]). A loss
//! names the place by a static word of this crate and a closed reason, never a value the frame
//! held, so the log can take it as it is (S7).

use std::fmt;

/// What one frame became: frames that go on to the far side, frames that go straight back to
/// the side it came from, and what could not be carried (for the log: names, never content, S7).
#[derive(Debug, Clone, PartialEq)]
pub struct Step<On, Back> {
    /// Frames for the far side, in order.
    pub on: Vec<On>,
    /// Frames back to the side the frame came from, in order.
    pub back: Vec<Back>,
    /// What the translation could not carry.
    pub lost: Vec<Loss>,
}

impl<On, Back> Default for Step<On, Back> {
    fn default() -> Self {
        Self {
            on: Vec::new(),
            back: Vec::new(),
            lost: Vec::new(),
        }
    }
}

impl<On, Back> Step<On, Back> {
    /// One frame on, nothing else.
    #[must_use]
    pub fn on(frame: On) -> Self {
        Self {
            on: vec![frame],
            ..Self::default()
        }
    }

    /// One frame back, nothing else.
    #[must_use]
    pub fn back(frame: Back) -> Self {
        Self {
            back: vec![frame],
            ..Self::default()
        }
    }

    /// Nothing said, one loss.
    #[must_use]
    pub fn lost(at: &'static str, reason: Reason) -> Self {
        Self {
            lost: vec![Loss { at, reason }],
            ..Self::default()
        }
    }

    /// Adds the losses of a conversion.
    #[must_use]
    pub fn with_lost(mut self, lost: Vec<Loss>) -> Self {
        self.lost.extend(lost);
        self
    }
}

/// One thing a translation could not carry: where (a method, an update kind or a field, as this
/// crate names it) and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loss {
    /// The method, `session/update` kind or field the loss happened at.
    pub at: &'static str,
    /// Why it could not be carried.
    pub reason: Reason,
}

impl Loss {
    /// A loss at `at` for `reason`.
    #[must_use]
    pub const fn new(at: &'static str, reason: Reason) -> Self {
        Self { at, reason }
    }
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.at, self.reason)
    }
}

/// Why something could not be carried between ACP v1 and v2 (ACP v2 migration guide, "Supporting
/// v1 and v2 side by side": a conversion reports what it cannot map).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The target version has no such message or field.
    NotInVersion,
    /// A value of an open v2 enum or union that v1's closed one cannot say.
    UnknownValue,
    /// The v1 party did not advertise the capability the message needs.
    NoCapability,
    /// v2's `null` clear: v1 reads `null` as "unchanged" ("Tool calls").
    NullClear,
    /// A diff: v1 has old and new text, v2 file changes and a patch; neither maps to the other
    /// ("Diff content").
    Diff,
    /// A terminal: v1's is the client's to run, v2's the agent's to display.
    Terminal,
    /// v1 location `line: 0`, which v2 refuses (lines start at 1).
    LineZero,
    /// A message with no content to say as v1 chunks.
    EmptyContent,
    /// v1's `pattern` on an elicitation string, which v2 dropped ("Elicitation").
    Pattern,
    /// A prompt's `idempotencyKey`, which v1 does not have.
    IdempotencyKey,
    /// A bound of the translator's state was reached and the oldest entry forgotten (S6).
    OverBound,
    /// The frame was not of the shape its version gives that message.
    Malformed,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotInVersion => "not in the other version",
            Self::UnknownValue => "a value the other version cannot say",
            Self::NoCapability => "not advertised by the v1 party",
            Self::NullClear => "a null clear v1 cannot say",
            Self::Diff => "a diff the other version shapes differently",
            Self::Terminal => "a terminal of another kind",
            Self::LineZero => "line 0, which v2 refuses",
            Self::EmptyContent => "no content",
            Self::Pattern => "an elicitation pattern v2 dropped",
            Self::IdempotencyKey => "an idempotency key v1 does not have",
            Self::OverBound => "a bound was reached",
            Self::Malformed => "not of its version's shape",
        })
    }
}
