//! The fenced code blocks of a Markdown page: the language and the words after it in the opening
//! fence, the body, and the line the fence opens on.

/// One fenced block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    /// The line its opening fence is on, from 1.
    pub(crate) line: usize,
    /// The first word of the info string: `json`, `toml`, `sh`.
    pub(crate) lang: String,
    /// The words after it.
    pub(crate) info: Vec<String>,
    /// What is between the fences, the fence's indentation taken off each line.
    pub(crate) body: String,
}

/// Every block of `text` fenced by three or more backticks, in order. A block left open runs to
/// the end of the page.
pub(crate) fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut open: Option<(Block, usize, usize)> = None;
    for (index, line) in text.lines().enumerate() {
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim_start();
        let ticks = trimmed.bytes().take_while(|byte| *byte == b'`').count();
        match open.take() {
            Some((block, fence, _)) if ticks >= fence && trimmed.trim_end().len() == ticks => {
                found.push(block);
            }
            Some((mut block, fence, at)) => {
                let kept = line.get(at.min(indent)..).unwrap_or_default();
                block.body.push_str(kept);
                block.body.push('\n');
                open = Some((block, fence, at));
            }
            None if ticks >= 3 => {
                let mut words = trimmed.get(ticks..).unwrap_or_default().split_whitespace();
                let lang = words.next().unwrap_or_default().to_owned();
                let block = Block {
                    line: index + 1,
                    lang,
                    info: words.map(str::to_owned).collect(),
                    body: String::new(),
                };
                open = Some((block, ticks, indent));
            }
            None => {}
        }
    }
    found.extend(open.map(|(block, ..)| block));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_gives_its_language_words_body_and_line() {
        let page = "text\n```json acp-v2 session/new\n{\"a\": 1}\n```\n  ```toml harnesses\n  x = 1\n  ```\n";
        let found = blocks(page);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].line, 2);
        assert_eq!(found[0].lang, "json");
        assert_eq!(found[0].info, ["acp-v2", "session/new"]);
        assert_eq!(found[0].body, "{\"a\": 1}\n");
        assert_eq!(found[1].body, "x = 1\n");
    }
}
