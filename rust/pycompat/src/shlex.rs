//! Python `shlex.quote`, `shlex.join` and `shlex.split` (posix mode,
//! `whitespace_split=True`), ported from Lib/shlex.py.

/// `shlex.quote(s)`
pub fn quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    let safe = |c: char| c.is_ascii_alphanumeric() || "%+,-./:=@_".contains(c);
    if s.chars().all(safe) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// `shlex.join(args)`
pub fn join<S: AsRef<str>>(args: &[S]) -> String {
    args.iter()
        .map(|a| quote(a.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `shlex.split(s)` (comments=False). `Err` carries the ValueError message
/// ("No closing quotation" / "No escaped character").
pub fn split(s: &str) -> Result<Vec<String>, String> {
    split_with(s, false)
}

/// `shlex.split(s, comments=...)` in posix mode.
pub fn split_with(s: &str, comments: bool) -> Result<Vec<String>, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut pos = 0usize;
    let mut out = Vec::new();
    let whitespace = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let is_quote = |c: char| c == '\'' || c == '"';
    let commenter = |c: char| comments && c == '#';
    // state: ' ' (between tokens), 'a' (in word), quote char, '\\' escape, None = eof
    let mut state: Option<char> = Some(' ');
    loop {
        // read_token
        let mut quoted = false;
        let mut escapedstate = ' ';
        let mut token = String::new();
        loop {
            let next = chars.get(pos).copied();
            if next.is_some() {
                pos += 1;
            }
            let Some(st) = state else {
                token.clear();
                break;
            };
            if st == ' ' {
                match next {
                    None => {
                        state = None;
                        break;
                    }
                    Some(c) if whitespace(c) => {
                        if !token.is_empty() || quoted {
                            break;
                        }
                        continue;
                    }
                    Some(c) if commenter(c) => {
                        skip_line(&chars, &mut pos);
                    }
                    Some('\\') => {
                        escapedstate = 'a';
                        state = Some('\\');
                    }
                    Some(c) if is_quote(c) => {
                        state = Some(c);
                    }
                    Some(c) => {
                        token.push(c);
                        state = Some('a');
                    }
                }
            } else if is_quote(st) {
                quoted = true;
                let Some(c) = next else {
                    return Err("No closing quotation".into());
                };
                if c == st {
                    state = Some('a');
                } else if c == '\\' && st == '"' {
                    escapedstate = st;
                    state = Some('\\');
                } else {
                    token.push(c);
                }
            } else if st == '\\' {
                let Some(c) = next else {
                    return Err("No escaped character".into());
                };
                if is_quote(escapedstate) && c != st && c != escapedstate {
                    token.push(st);
                }
                token.push(c);
                state = Some(escapedstate);
            } else {
                // 'a'
                match next {
                    None => {
                        state = None;
                        break;
                    }
                    Some(c) if whitespace(c) => {
                        state = Some(' ');
                        if !token.is_empty() || quoted {
                            break;
                        }
                        continue;
                    }
                    Some(c) if commenter(c) => {
                        skip_line(&chars, &mut pos);
                        state = Some(' ');
                        if !token.is_empty() || quoted {
                            break;
                        }
                        continue;
                    }
                    Some(c) if is_quote(c) => state = Some(c),
                    Some('\\') => {
                        escapedstate = 'a';
                        state = Some('\\');
                    }
                    Some(c) => token.push(c),
                }
            }
        }
        if !quoted && token.is_empty() {
            return Ok(out);
        }
        out.push(token);
    }
}

fn skip_line(chars: &[char], pos: &mut usize) {
    while *pos < chars.len() {
        let c = chars[*pos];
        *pos += 1;
        if c == '\n' {
            break;
        }
    }
}
