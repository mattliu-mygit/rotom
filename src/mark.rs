//! The Rotom AI mark: the last line of every Slack message Rotom edits or sends, so readers can
//! tell Rotom wrote it, since it posts as Matt. In Slack's mrkdwn, `_…_` is italics.

/// The last line of a message of Matt's that Rotom edited, such as the link swap.
pub const EDITED: &str = "_edited by Rotom AI_";
/// The last line of a reply Rotom sent.
pub const SENT: &str = "_sent by Rotom AI_";

/// `text` with `mark` as its last line.
pub fn append(text: &str, mark: &str) -> String {
    format!("{}\n{mark}", text.trim_end())
}

/// Whether `text` already ends with either mark, so Rotom wrote or edited it already.
pub fn has_mark(text: &str) -> bool {
    let last = text.trim_end().lines().last().unwrap_or_default().trim();
    last == EDITED || last == SENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_puts_the_mark_on_a_line_of_its_own() {
        assert_eq!(
            append("PR is up\n", EDITED),
            "PR is up\n_edited by Rotom AI_"
        );
    }

    #[test]
    fn a_message_ending_with_either_mark_has_it() {
        assert!(has_mark(&append("done", EDITED)));
        assert!(has_mark("thanks\n_sent by Rotom AI_  \n"));
        assert!(!has_mark("_edited by Rotom AI_ came first\nthen this"));
        assert!(!has_mark(""));
    }
}
