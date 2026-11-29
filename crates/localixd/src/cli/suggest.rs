//! "Did you mean …?" after an unknown command or option, as commander 15.1.0 says it
//! (`lib/suggestSimilar.js`): the candidates within three edits (optimal string alignment, an
//! adjacent swap one edit) and more than 40% alike, the closest ones only.

/// Beyond this many edits nothing is suggested.
const MOST_EDITS: usize = 3;

/// The optimal string alignment distance of `a` and `b`, in characters; past [`MOST_EDITS`] of
/// a length difference alone, the longer length.
fn edits(a: &[char], b: &[char]) -> usize {
    if a.len().abs_diff(b.len()) > MOST_EDITS {
        return a.len().max(b.len());
    }
    let mut d = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        if let Some(first) = row.first_mut() {
            *first = i;
        }
    }
    if let Some(first) = d.first_mut() {
        for (j, cell) in first.iter_mut().enumerate() {
            *cell = j;
        }
    }
    for j in 1..=b.len() {
        for i in 1..=a.len() {
            let at = |d: &[Vec<usize>], i: usize, j: usize| {
                d.get(i).and_then(|row| row.get(j)).copied().unwrap_or(0)
            };
            let cost = usize::from(a.get(i - 1) != b.get(j - 1));
            let mut best = (at(&d, i - 1, j) + 1)
                .min(at(&d, i, j - 1) + 1)
                .min(at(&d, i - 1, j - 1) + cost);
            if i > 1 && j > 1 && a.get(i - 1) == b.get(j - 2) && a.get(i - 2) == b.get(j - 1) {
                best = best.min(at(&d, i - 2, j - 2) + 1);
            }
            if let Some(cell) = d.get_mut(i).and_then(|row| row.get_mut(j)) {
                *cell = best;
            }
        }
    }
    d.get(a.len())
        .and_then(|row| row.get(b.len()))
        .copied()
        .unwrap_or(0)
}

/// The suggestion line for `word` among `candidates` (each once, the first kept), or nothing:
/// `\n(Did you mean x?)`, `\n(Did you mean one of x, y?)`. A `--long` word is compared without
/// its dashes, with options' longs.
#[must_use]
pub(crate) fn similar(word: &str, candidates: &[&str]) -> String {
    let options = word.starts_with("--");
    let strip = |text: &str| -> Vec<char> {
        let text = if options {
            text.get(2..).unwrap_or_default()
        } else {
            text
        };
        text.chars().collect()
    };
    let wanted = strip(word);
    let mut seen: Vec<&str> = Vec::with_capacity(candidates.len());
    let mut best = MOST_EDITS;
    let mut closest: Vec<&str> = Vec::new();
    for &candidate in candidates {
        if seen.contains(&candidate) {
            continue;
        }
        seen.push(candidate);
        let chars = strip(candidate);
        if chars.len() <= 1 {
            continue;
        }
        let distance = edits(&wanted, &chars);
        let length = wanted.len().max(chars.len());
        // (length - distance) / length > 0.4, in whole numbers.
        if length.saturating_sub(distance) * 5 <= length * 2 {
            continue;
        }
        if distance < best {
            best = distance;
            closest = vec![candidate];
        } else if distance == best {
            closest.push(candidate);
        }
    }
    closest.sort_unstable();
    match closest.as_slice() {
        [] => String::new(),
        [one] => format!("\n(Did you mean {one}?)"),
        many => format!("\n(Did you mean one of {}?)", many.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_command_is_suggested() {
        let names = ["serve", "acp", "harnesses", "harness", "devices", "help"];
        assert_eq!(similar("sevre", &names), "\n(Did you mean serve?)");
        assert_eq!(similar("harnes", &names), "\n(Did you mean harness?)");
        assert_eq!(similar("zzzzzz", &names), "");
    }

    #[test]
    fn options_are_compared_without_their_dashes() {
        let longs = ["--json", "--help", "--help", "--version"];
        assert_eq!(similar("--jsno", &longs), "\n(Did you mean --json?)");
        assert_eq!(similar("--hlep", &longs), "\n(Did you mean --help?)");
    }

    #[test]
    fn a_swap_is_one_edit() {
        let a: Vec<char> = "ab".chars().collect();
        let b: Vec<char> = "ba".chars().collect();
        assert_eq!(edits(&a, &b), 1);
    }
}
