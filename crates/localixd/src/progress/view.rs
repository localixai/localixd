//! A command's steps as lines of a terminal, from the events told so far and the moment of the
//! frame: a spinner on the step that runs, a bar under a download, a tick and the time each
//! took once done. Pure: the drawer gives it the time since the command began and the bytes.

use std::time::Duration;

use super::Event;

/// The spinner's frames, one each [`FRAME`].
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// How long one frame of the spinner shows.
pub(super) const FRAME: Duration = Duration::from_millis(80);

/// The bar's cells.
const BAR: usize = 24;

/// How lines are drawn: in colour or not, and how wide the terminal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Whether colours are drawn (`NO_COLOR` unset).
    pub color: bool,
    /// The terminal's columns.
    pub width: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Running,
    Done(Duration),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    label: String,
    download: bool,
    began: Duration,
    state: State,
}

/// The steps told so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    rows: Vec<Row>,
}

impl View {
    /// `event`, told `now` after the command began.
    pub fn apply(&mut self, event: Event, now: Duration) {
        match event {
            Event::Started { label, download } => self.rows.push(Row {
                label,
                download,
                began: now,
                state: State::Running,
            }),
            Event::Ended { ok } => {
                if let Some(row) = self
                    .rows
                    .iter_mut()
                    .rev()
                    .find(|row| row.state == State::Running)
                {
                    row.state = if ok {
                        State::Done(now.saturating_sub(row.began))
                    } else {
                        State::Failed
                    };
                }
            }
        }
    }

    /// The lines of the frame `now`, the running download at `bytes` (so far, declared).
    #[must_use]
    pub fn lines(&self, now: Duration, bytes: (u64, Option<u64>), look: Look) -> Vec<String> {
        let paint = Paint(look.color);
        let wide = self
            .rows
            .iter()
            .map(|row| row.label.chars().count())
            .max()
            .unwrap_or(0);
        // The time beside each label: a tick, a space and the room for `12.3s` to its left.
        let label_width = wide.min(look.width.saturating_sub(12).max(12));
        self.rows
            .iter()
            .flat_map(|row| {
                let label = fit(&row.label, label_width);
                match row.state {
                    State::Done(took) => vec![format!(
                        "  {} {label}  {}",
                        paint.green("✓"),
                        paint.dim(&seconds(took))
                    )],
                    State::Failed => vec![format!("  {} {label}", paint.red("✗"))],
                    State::Running => {
                        let frames = now.as_millis() / FRAME.as_millis();
                        let index = usize::try_from(frames).unwrap_or(0) % SPINNER.len();
                        let spin = paint.cyan(SPINNER.get(index).copied().unwrap_or("·"));
                        let elapsed = now.saturating_sub(row.began);
                        let head = format!("  {spin} {label}  {}", paint.dim(&seconds(elapsed)));
                        if row.download {
                            vec![head, format!("    {}", download(bytes, elapsed, paint))]
                        } else {
                            vec![head]
                        }
                    }
                }
            })
            .collect()
    }
}

/// A download's bar, its bytes and its speed.
fn download((seen, total): (u64, Option<u64>), elapsed: Duration, paint: Paint) -> String {
    let rate = rate(seen, elapsed);
    match total.filter(|total| *total > 0) {
        Some(total) => {
            let filled =
                usize::try_from(seen.min(total).saturating_mul(BAR as u64) / total).unwrap_or(BAR);
            let bar = format!(
                "{}{}",
                paint.cyan(&"━".repeat(filled)),
                paint.dim(&"─".repeat(BAR.saturating_sub(filled)))
            );
            format!(
                "{bar}  {} / {}  {}",
                size(seen),
                size(total),
                paint.dim(&rate)
            )
        }
        None => format!("{}  {}", size(seen), paint.dim(&rate)),
    }
}

/// `text` cut to `width` characters (an ellipsis last) or padded to them.
fn fit(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return format!("{text}{}", " ".repeat(width - count));
    }
    let kept: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// A duration as a person reads it: `0.4s`, `12s`, `2m 05s`.
fn seconds(took: Duration) -> String {
    let secs = took.as_secs();
    if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else if secs >= 10 {
        format!("{secs}s")
    } else {
        format!("{}.{}s", secs, took.subsec_millis() / 100)
    }
}

/// A size in bytes: `512 B`, `48 KB`, `14.2 MB`.
fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        _ => format!("{}.{} MB", bytes / 1_000_000, bytes % 1_000_000 / 100_000),
    }
}

/// Bytes a second so far.
fn rate(seen: u64, elapsed: Duration) -> String {
    let millis = u64::try_from(elapsed.as_millis())
        .unwrap_or(u64::MAX)
        .max(1);
    format!("{}/s", size(seen.saturating_mul(1_000) / millis))
}

/// Colours, or none.
#[derive(Debug, Clone, Copy)]
struct Paint(bool);

impl Paint {
    fn wrap(self, code: &str, text: &str) -> String {
        if self.0 {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
    fn green(self, text: &str) -> String {
        self.wrap("32", text)
    }
    fn red(self, text: &str) -> String {
        self.wrap("31", text)
    }
    fn cyan(self, text: &str) -> String {
        self.wrap("36", text)
    }
    fn dim(self, text: &str) -> String {
        self.wrap("2", text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Look = Look {
        color: false,
        width: 100,
    };

    fn started(label: &str, download: bool) -> Event {
        Event::Started {
            label: label.to_owned(),
            download,
        }
    }

    #[test]
    fn a_step_spins_while_it_runs_and_says_its_time_once_done() {
        let mut view = View::default();
        view.apply(started("Reading the ACP registry", false), Duration::ZERO);
        let frame = view.lines(Duration::from_millis(1_250), (0, None), PLAIN);
        assert_eq!(frame, ["  ⠴ Reading the ACP registry  1.2s"]);
        view.apply(Event::Ended { ok: true }, Duration::from_millis(1_400));
        let frame = view.lines(Duration::from_secs(9), (0, None), PLAIN);
        assert_eq!(frame, ["  ✓ Reading the ACP registry  1.4s"]);
    }

    #[test]
    fn a_download_draws_its_bar_bytes_and_speed() {
        let mut view = View::default();
        view.apply(started("Downloading", true), Duration::ZERO);
        let frame = view.lines(Duration::from_secs(2), (6_000_000, Some(12_000_000)), PLAIN);
        let bar = format!("{}{}", "━".repeat(12), "─".repeat(12));
        assert_eq!(
            frame,
            [
                "  ⠴ Downloading  2.0s".to_owned(),
                format!("    {bar}  6.0 MB / 12.0 MB  3.0 MB/s"),
            ]
        );
        let open_ended = view.lines(Duration::from_secs(2), (48_000, None), PLAIN);
        assert_eq!(open_ended, ["  ⠴ Downloading  2.0s", "    48 KB  24 KB/s"]);
        view.apply(Event::Ended { ok: true }, Duration::from_secs(3));
        let done = view.lines(Duration::from_secs(3), (0, None), PLAIN);
        assert_eq!(
            done,
            ["  ✓ Downloading  3.0s"],
            "the bar goes once it is done"
        );
    }

    #[test]
    fn a_failed_step_is_crossed_and_labels_line_up() {
        let mut view = View::default();
        view.apply(started("One", false), Duration::ZERO);
        view.apply(Event::Ended { ok: true }, Duration::from_secs(1));
        view.apply(started("A longer one", false), Duration::from_secs(1));
        view.apply(Event::Ended { ok: false }, Duration::from_secs(2));
        let frame = view.lines(Duration::from_secs(3), (0, None), PLAIN);
        assert_eq!(frame, ["  ✓ One           1.0s", "  ✗ A longer one"]);
    }

    #[test]
    fn colours_are_drawn_only_when_asked() {
        let mut view = View::default();
        view.apply(started("Done", false), Duration::ZERO);
        view.apply(Event::Ended { ok: true }, Duration::ZERO);
        let look = Look {
            color: true,
            width: 100,
        };
        let frame = view.lines(Duration::ZERO, (0, None), look);
        assert_eq!(frame, ["  \x1b[32m✓\x1b[0m Done  \x1b[2m0.0s\x1b[0m"]);
    }

    #[test]
    fn sizes_and_times_read_as_a_person_reads_them() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(48_900), "48 KB");
        assert_eq!(size(14_250_000), "14.2 MB");
        assert_eq!(seconds(Duration::from_millis(400)), "0.4s");
        assert_eq!(seconds(Duration::from_secs(12)), "12s");
        assert_eq!(seconds(Duration::from_secs(125)), "2m 05s");
        assert_eq!(fit("abcdef", 4), "abc…");
    }
}
