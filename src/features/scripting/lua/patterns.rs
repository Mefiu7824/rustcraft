//! Silnik dopasowywania wzorców Lua 5.4 (`string.find`, `match`, `gsub`, `gmatch`) z limitem kroków
//! nawrotów (ochrona przed ReDoS). Obsługuje klasy `%a %d %w %s %l %u %p %x %c`, zbiory `[...]`,
//! kwantyfikatory `* + - ?`, kotwice `^`/`$` oraz przechwytywania `(...)`.

const MAX_MATCH_STEPS: usize = 20_000;

/// Wynik pojedynczego dopasowania wzorca w bajtach źródła.
#[derive(Clone, Debug)]
pub struct PatternMatch {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<String>,
}

/// Wyszukuje pierwsze dopasowanie wzorca Lua w `text` od indeksu bajtowego `init`.
pub fn pattern_find(
    text: &str,
    pattern: &str,
    init: usize,
    plain: bool,
) -> Result<Option<PatternMatch>, String> {
    let t = text.as_bytes();
    let p = pattern.as_bytes();
    let start_pos = init.min(t.len());
    if plain {
        if p.is_empty() {
            return Ok(Some(PatternMatch {
                start: start_pos,
                end: start_pos,
                captures: Vec::new(),
            }));
        }
        if let Some(rel) = t[start_pos..].windows(p.len()).position(|w| w == p) {
            let s = start_pos + rel;
            return Ok(Some(PatternMatch {
                start: s,
                end: s + p.len(),
                captures: Vec::new(),
            }));
        }
        return Ok(None);
    }

    let anchored = p.first() == Some(&b'^');
    let p_start = usize::from(anchored);
    let mut steps = 0usize;

    let mut pos = start_pos;
    loop {
        let mut caps = Vec::new();
        if let Some(end) = match_here(t, pos, p, p_start, &mut caps, &mut steps)? {
            let captures = caps
                .into_iter()
                .map(|(cs, ce)| String::from_utf8_lossy(&t[cs..ce]).into_owned())
                .collect();
            return Ok(Some(PatternMatch {
                start: pos,
                end,
                captures,
            }));
        }
        if anchored || pos >= t.len() {
            break;
        }
        pos += 1;
    }
    Ok(None)
}

/// Zastępuje dopasowania wzorca w `text` napisem `repl` (ze wsparciem `%0`..`%9` oraz `%%`).
pub fn pattern_gsub(
    text: &str,
    pattern: &str,
    repl: &str,
    limit: Option<usize>,
) -> Result<(String, usize), String> {
    let bytes = text.as_bytes();
    let max_n = limit.unwrap_or(usize::MAX);
    let mut out = String::with_capacity(bytes.len());
    let mut count = 0usize;
    let mut cursor = 0usize;
    let anchored = pattern.starts_with('^');

    while count < max_n && cursor <= bytes.len() {
        let Some(m) = pattern_find(text, pattern, cursor, false)? else {
            break;
        };
        if anchored && m.start > 0 {
            break;
        }
        out.push_str(&String::from_utf8_lossy(&bytes[cursor..m.start]));
        let full_match = String::from_utf8_lossy(&bytes[m.start..m.end]);
        expand_replacement(repl, &full_match, &m.captures, &mut out);
        count += 1;
        if m.end == m.start {
            if m.end < bytes.len() {
                if let Some(tail) = text.get(m.end..) {
                    let ch_len = tail.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    out.push_str(&tail[..ch_len]);
                    cursor = m.end + ch_len;
                } else {
                    out.push_str(&String::from_utf8_lossy(&bytes[m.end..m.end + 1]));
                    cursor = m.end + 1;
                }
            } else {
                cursor = bytes.len() + 1;
                break;
            }
        } else {
            cursor = m.end;
        }
        if anchored {
            break;
        }
    }
    if cursor <= bytes.len() {
        out.push_str(&String::from_utf8_lossy(&bytes[cursor..]));
    }
    Ok((out, count))
}

/// Zbiera wszystkie dopasowania dla `string.gmatch`.
pub fn pattern_gmatch_all(text: &str, pattern: &str) -> Result<Vec<Vec<String>>, String> {
    let bytes = text.as_bytes();
    let mut results = Vec::new();
    let mut cursor = 0usize;
    let pat = pattern.strip_prefix('^').unwrap_or(pattern);

    while cursor <= bytes.len() {
        let Some(m) = pattern_find(text, pat, cursor, false)? else {
            break;
        };
        if m.captures.is_empty() {
            results.push(vec![
                String::from_utf8_lossy(&bytes[m.start..m.end]).into_owned()
            ]);
        } else {
            results.push(m.captures);
        }
        if m.end == m.start {
            cursor = m.end + 1;
        } else {
            cursor = m.end;
        }
        if results.len() >= 10_000 {
            return Err("gmatch iteration limit exceeded".to_string());
        }
    }
    Ok(results)
}

fn expand_replacement(repl: &str, full_match: &str, captures: &[String], out: &mut String) {
    let bytes = repl.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next == b'%' {
                out.push('%');
            } else if next == b'0' {
                out.push_str(full_match);
            } else if next.is_ascii_digit() {
                let idx = (next - b'1') as usize;
                if let Some(c) = captures.get(idx) {
                    out.push_str(c);
                }
            } else {
                out.push(next as char);
            }
            i += 2;
        } else {
            let ch = repl[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
}

fn match_here(
    t: &[u8],
    ti: usize,
    p: &[u8],
    pi: usize,
    caps: &mut Vec<(usize, usize)>,
    steps: &mut usize,
) -> Result<Option<usize>, String> {
    *steps += 1;
    if *steps > MAX_MATCH_STEPS {
        return Err("pattern too complex (backtracking limit exceeded)".to_string());
    }
    if pi >= p.len() {
        return Ok(Some(ti));
    }

    match p[pi] {
        b'(' => {
            let cap_idx = caps.len();
            caps.push((ti, ti));
            let res = match_here(t, ti, p, pi + 1, caps, steps)?;
            if res.is_none() {
                caps.truncate(cap_idx);
            }
            return Ok(res);
        }
        b')' => {
            // Zamknij najbardziej wewnętrzne otwarte przechwytywanie
            if let Some(slot) = caps.iter_mut().rev().find(|c| c.1 == c.0 && c.0 <= ti) {
                let prev = *slot;
                slot.1 = ti;
                let res = match_here(t, ti, p, pi + 1, caps, steps)?;
                if res.is_none() {
                    if let Some(s) = caps.iter_mut().rev().find(|c| c.0 == prev.0 && c.1 == ti) {
                        *s = prev;
                    }
                }
                return Ok(res);
            }
            return Err("unfinished or unexpected ')' in pattern".to_string());
        }
        b'$' if pi + 1 == p.len() => {
            return Ok((ti == t.len()).then_some(ti));
        }
        _ => {}
    }

    let item_end = class_end(p, pi)?;
    let quant = p.get(item_end).copied();
    match quant {
        Some(b'*') => match_max(t, ti, p, pi, item_end, item_end + 1, 0, caps, steps),
        Some(b'+') => match_max(t, ti, p, pi, item_end, item_end + 1, 1, caps, steps),
        Some(b'-') => match_min(t, ti, p, pi, item_end, item_end + 1, caps, steps),
        Some(b'?') => {
            if ti < t.len() && single_match(t[ti], p, pi, item_end) {
                let saved = caps.len();
                if let Some(end) = match_here(t, ti + 1, p, item_end + 1, caps, steps)? {
                    return Ok(Some(end));
                }
                caps.truncate(saved);
            }
            match_here(t, ti, p, item_end + 1, caps, steps)
        }
        _ => {
            if ti < t.len() && single_match(t[ti], p, pi, item_end) {
                match_here(t, ti + 1, p, item_end, caps, steps)
            } else {
                Ok(None)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn match_max(
    t: &[u8],
    ti: usize,
    p: &[u8],
    pi: usize,
    item_end: usize,
    next_pi: usize,
    min_count: usize,
    caps: &mut Vec<(usize, usize)>,
    steps: &mut usize,
) -> Result<Option<usize>, String> {
    let mut count = 0usize;
    while ti + count < t.len() && single_match(t[ti + count], p, pi, item_end) {
        count += 1;
    }
    while count >= min_count {
        let saved = caps.len();
        if let Some(end) = match_here(t, ti + count, p, next_pi, caps, steps)? {
            return Ok(Some(end));
        }
        caps.truncate(saved);
        if count == 0 {
            break;
        }
        count -= 1;
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn match_min(
    t: &[u8],
    ti: usize,
    p: &[u8],
    pi: usize,
    item_end: usize,
    next_pi: usize,
    caps: &mut Vec<(usize, usize)>,
    steps: &mut usize,
) -> Result<Option<usize>, String> {
    let mut cur = ti;
    loop {
        let saved = caps.len();
        if let Some(end) = match_here(t, cur, p, next_pi, caps, steps)? {
            return Ok(Some(end));
        }
        caps.truncate(saved);
        if cur < t.len() && single_match(t[cur], p, pi, item_end) {
            cur += 1;
        } else {
            return Ok(None);
        }
    }
}

fn class_end(p: &[u8], pi: usize) -> Result<usize, String> {
    match p[pi] {
        b'%' => {
            if pi + 1 >= p.len() {
                return Err("malformed pattern (ends with '%')".to_string());
            }
            Ok(pi + 2)
        }
        b'[' => {
            let mut i = pi + 1;
            if i < p.len() && p[i] == b'^' {
                i += 1;
            }
            if i < p.len() && p[i] == b']' {
                i += 1;
            }
            while i < p.len() && p[i] != b']' {
                if p[i] == b'%' && i + 1 < p.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i >= p.len() {
                return Err("malformed pattern (missing ']')".to_string());
            }
            Ok(i + 1)
        }
        _ => Ok(pi + 1),
    }
}

fn single_match(ch: u8, p: &[u8], pi: usize, end: usize) -> bool {
    match p[pi] {
        b'.' => true,
        b'%' => match_class(ch, p[pi + 1]),
        b'[' => match_bracket_class(ch, &p[pi + 1..end - 1]),
        lit => ch == lit,
    }
}

fn match_class(ch: u8, cls: u8) -> bool {
    let res = match cls.to_ascii_lowercase() {
        b'a' => ch.is_ascii_alphabetic(),
        b'c' => ch.is_ascii_control(),
        b'd' => ch.is_ascii_digit(),
        b'l' => ch.is_ascii_lowercase(),
        b'p' => ch.is_ascii_punctuation(),
        b's' => ch.is_ascii_whitespace(),
        b'u' => ch.is_ascii_uppercase(),
        b'w' => ch.is_ascii_alphanumeric(),
        b'x' => ch.is_ascii_hexdigit(),
        b'z' => ch == 0,
        _ => return ch == cls,
    };
    if cls.is_ascii_uppercase() { !res } else { res }
}

fn match_bracket_class(ch: u8, inner: &[u8]) -> bool {
    let (negated, slice) = if inner.first() == Some(&b'^') {
        (true, &inner[1..])
    } else {
        (false, inner)
    };
    let mut matched = false;
    let mut i = 0;
    while i < slice.len() {
        if slice[i] == b'%' && i + 1 < slice.len() {
            if match_class(ch, slice[i + 1]) {
                matched = true;
                break;
            }
            i += 2;
        } else if i + 2 < slice.len() && slice[i + 1] == b'-' {
            if ch >= slice[i] && ch <= slice[i + 2] {
                matched = true;
                break;
            }
            i += 3;
        } else {
            if ch == slice[i] {
                matched = true;
                break;
            }
            i += 1;
        }
    }
    if negated { !matched } else { matched }
}

#[cfg(test)]
mod utf8_safety_tests {
    use super::*;

    #[test]
    fn multibyte_utf8_never_panics_on_byte_offsets() {
        let text = "zażółć gęślą 🚀";
        assert!(pattern_find(text, "gę", 3, true).is_ok());
        assert!(pattern_gsub(text, ".", "x", Some(10)).is_ok());
        assert!(pattern_gmatch_all(text, ".").is_ok());
    }
}
