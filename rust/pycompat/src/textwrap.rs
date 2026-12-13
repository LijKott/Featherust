//! Python `textwrap.wrap` / `textwrap.fill` with the default options
//! (expand_tabs, replace_whitespace, drop_whitespace, break_long_words,
//! break_on_hyphens; no fix_sentence_endings, no max_lines), ported from
//! Lib/textwrap.py including its `wordsep_re` chunking. Widths count code points.

use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

/// Options for [`wrap_with`]; `Default` matches `textwrap.TextWrapper()`.
#[derive(Clone, Debug)]
pub struct Options {
    pub width: usize,
    pub initial_indent: String,
    pub subsequent_indent: String,
    pub break_long_words: bool,
    pub break_on_hyphens: bool,
    pub drop_whitespace: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            width: 70,
            initial_indent: String::new(),
            subsequent_indent: String::new(),
            break_long_words: true,
            break_on_hyphens: true,
            drop_whitespace: true,
        }
    }
}

const WS: &[char] = &['\t', '\n', '\x0b', '\x0c', '\r', ' '];

fn is_ws(c: char) -> bool {
    WS.contains(&c)
}

/// Python `\d` (Unicode decimal digit, category Nd).
pub(crate) fn is_digit(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_digit();
    }
    c.general_category() == GeneralCategory::DecimalNumber
}

/// Python `\w` in a str pattern: `str.isalnum()` or `_`.
pub(crate) fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    use GeneralCategory::*;
    matches!(
        c.general_category(),
        UppercaseLetter
            | LowercaseLetter
            | TitlecaseLetter
            | ModifierLetter
            | OtherLetter
            | DecimalNumber
            | LetterNumber
            | OtherNumber
    )
}

fn is_letter(c: char) -> bool {
    is_word(c) && !is_digit(c)
}

fn is_word_punct(c: char) -> bool {
    is_word(c) || "!\"'&.,?".contains(c)
}

/// `TextWrapper._split` with break_on_hyphens: chunks per `wordsep_re`.
fn split_chunks(t: &[char], break_on_hyphens: bool) -> Vec<String> {
    let n = t.len();
    let at = |i: isize| -> Option<char> {
        if i >= 0 && (i as usize) < n {
            Some(t[i as usize])
        } else {
            None
        }
    };
    let mut chunks = Vec::new();
    let mut i = 0usize;
    // em-dash lookahead: -{2,} followed by \w, starting at j
    let dashes_then_word = |j: usize| -> bool {
        let mut k = j;
        while k < n && t[k] == '-' {
            k += 1;
        }
        k - j >= 2 && k < n && is_word(t[k])
    };
    while i < n {
        let end;
        if is_ws(t[i]) {
            let mut k = i;
            while k < n && is_ws(t[k]) {
                k += 1;
            }
            end = k;
        } else if !break_on_hyphens {
            let mut k = i;
            while k < n && !is_ws(t[k]) {
                k += 1;
            }
            end = k;
        } else if i > 0 && is_word_punct(t[i - 1]) && dashes_then_word(i) {
            let mut k = i;
            while k < n && t[k] == '-' {
                k += 1;
            }
            end = k;
        } else {
            // nws+? followed by hyphen-break | end-of-word | em-dash
            let mut j = i + 1;
            loop {
                let ji = j as isize;
                // (a) hyphenated word break
                if j < n && t[j] == '-' {
                    let lb1 =
                        at(ji - 2).is_some_and(is_letter) && at(ji - 1).is_some_and(is_letter);
                    let lb2 = at(ji - 3).is_some_and(is_letter)
                        && at(ji - 2) == Some('-')
                        && at(ji - 1).is_some_and(is_letter);
                    let la = at(ji + 1).is_some_and(is_letter)
                        && (at(ji + 2).is_some_and(is_letter)
                            || (at(ji + 2) == Some('-') && at(ji + 3).is_some_and(is_letter)));
                    if (lb1 || lb2) && la {
                        end = j + 1;
                        break;
                    }
                }
                // (b) end of word
                if j >= n || is_ws(t[j]) {
                    end = j;
                    break;
                }
                // (c) em-dash
                if is_word_punct(t[j - 1]) && dashes_then_word(j) {
                    end = j;
                    break;
                }
                j += 1;
            }
        }
        chunks.push(t[i..end].iter().collect());
        i = end;
    }
    chunks
}

fn munge(text: &str) -> Vec<char> {
    // expandtabs(8) then translate whitespace to spaces
    let mut out = Vec::new();
    let mut col = 0usize;
    for c in text.chars() {
        if c == '\t' {
            let spaces = 8 - (col % 8);
            out.extend(std::iter::repeat_n(' ', spaces));
            col += spaces;
        } else if c == '\n' || c == '\r' {
            out.push(' ');
            col = 0;
        } else if is_ws(c) {
            out.push(' ');
            col += 1;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

fn clen(s: &str) -> usize {
    s.chars().count()
}

/// `textwrap.wrap(text, width)`
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    wrap_with(
        text,
        &Options {
            width,
            ..Options::default()
        },
    )
}

/// `textwrap.fill(text, width)`
pub fn fill(text: &str, width: usize) -> String {
    wrap(text, width).join("\n")
}

/// `textwrap.fill(text, width, initial_indent=..., subsequent_indent=...)`
pub fn fill_indent(
    text: &str,
    width: usize,
    initial_indent: &str,
    subsequent_indent: &str,
) -> String {
    wrap_with(
        text,
        &Options {
            width,
            initial_indent: initial_indent.into(),
            subsequent_indent: subsequent_indent.into(),
            ..Options::default()
        },
    )
    .join("\n")
}

/// `TextWrapper(**opts).wrap(text)`. Width 0 (a ValueError in Python) yields no lines.
pub fn wrap_with(text: &str, o: &Options) -> Vec<String> {
    let t = munge(text);
    let mut chunks = split_chunks(&t, o.break_on_hyphens);
    let mut lines: Vec<String> = Vec::new();
    if o.width == 0 {
        return lines;
    }
    chunks.reverse();
    while !chunks.is_empty() {
        let mut cur_line: Vec<String> = Vec::new();
        let mut cur_len = 0usize;
        let indent = if lines.is_empty() {
            &o.initial_indent
        } else {
            &o.subsequent_indent
        };
        let width = o.width as isize - clen(indent) as isize;
        if o.drop_whitespace
            && !lines.is_empty()
            && chunks
                .last()
                .is_some_and(|c| c.trim_matches(is_py_space).is_empty())
        {
            chunks.pop();
        }
        while let Some(last) = chunks.last() {
            let l = clen(last);
            if (cur_len + l) as isize <= width {
                cur_len += l;
                cur_line.push(chunks.pop().unwrap_or_default());
            } else {
                break;
            }
        }
        if chunks.last().is_some_and(|c| clen(c) as isize > width) {
            handle_long_word(&mut chunks, &mut cur_line, cur_len, width, o);
        }
        if o.drop_whitespace
            && cur_line
                .last()
                .is_some_and(|c| c.trim_matches(is_py_space).is_empty())
        {
            cur_line.pop();
        }
        if !cur_line.is_empty() {
            lines.push(format!("{indent}{}", cur_line.concat()));
        }
    }
    lines
}

/// Python `str.strip()` whitespace (`str.isspace`).
pub(crate) fn is_py_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\x0b' | '\x0c' | '\r' | '\x1c'..='\x1f' | ' ' | '\u{85}'
    ) || (!c.is_ascii() && c.is_whitespace())
}

fn handle_long_word(
    rev: &mut Vec<String>,
    cur_line: &mut Vec<String>,
    cur_len: usize,
    width: isize,
    o: &Options,
) {
    let space_left: isize = if width < 1 {
        1
    } else {
        width - cur_len as isize
    };
    if o.break_long_words && space_left > 0 {
        let Some(last) = rev.last_mut() else { return };
        let chunk: Vec<char> = last.chars().collect();
        let mut end = space_left as usize;
        if o.break_on_hyphens && chunk.len() > end {
            // chunk.rfind('-', 0, space_left)
            if let Some(h) = chunk[..end].iter().rposition(|&c| c == '-')
                && h > 0
                && chunk[..h].iter().any(|&c| c != '-')
            {
                end = h + 1;
            }
        }
        let end = end.min(chunk.len());
        cur_line.push(chunk[..end].iter().collect());
        *last = chunk[end..].iter().collect();
    } else if cur_line.is_empty() {
        // only reachable when break_long_words is false
        if let Some(last) = rev.pop() {
            cur_line.push(last);
        }
    }
}
