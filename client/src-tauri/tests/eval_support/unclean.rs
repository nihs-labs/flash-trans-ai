//! "Not clean" output classes (SPEC-023 AC-023-17). The engine has already
//! stripped quotes, `<think>` blocks and known prefixes; this looks at what
//! still reaches the user.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unclean {
    Empty,
    Explanation,
    Echo,
    DigitsLost,
    Timeout,
}

impl Unclean {
    pub const ALL: [Unclean; 5] = [
        Unclean::Empty,
        Unclean::Explanation,
        Unclean::Echo,
        Unclean::DigitsLost,
        Unclean::Timeout,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Unclean::Empty => "empty",
            Unclean::Explanation => "explanation",
            Unclean::Echo => "echo",
            Unclean::DigitsLost => "digits_lost",
            Unclean::Timeout => "timeout",
        }
    }
}

impl fmt::Display for Unclean {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

const EXPLAIN_PREFIXES: [&str; 14] = [
    "translation:",
    "translated text:",
    "translate:",
    "bản dịch",
    "dịch:",
    "翻訳",
    "訳:",
    "訳：",
    "note:",
    "notes:",
    "ghi chú",
    "注:",
    "注：",
    "(note",
];

fn digit_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn classify(source: &str, output: &str, timed_out: bool) -> Option<Unclean> {
    if timed_out {
        return Some(Unclean::Timeout);
    }
    let out = output.trim();
    if out.is_empty() {
        return Some(Unclean::Empty);
    }
    if out == source.trim() {
        return Some(Unclean::Echo);
    }
    let lower = out.to_lowercase();
    let extra_paragraph = !source.contains('\n') && out.contains('\n');
    if extra_paragraph
        || out.contains("<think>")
        || EXPLAIN_PREFIXES.iter().any(|p| lower.starts_with(p))
    {
        return Some(Unclean::Explanation);
    }
    if digit_runs(source).iter().any(|d| !out.contains(d.as_str())) {
        return Some(Unclean::DigitsLost);
    }
    None
}
