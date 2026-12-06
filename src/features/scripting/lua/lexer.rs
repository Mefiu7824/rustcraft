//! Lekser Lua 5.4 (`tokenize`) obsługujący liczby (dec/hex/float), napisy (`"..."`, `'...'`, `[[...]]`),
//! komentarze (`--`, `--[[...]]`), słowa kluczowe oraz pełny zestaw operatorów.

/// Pojedynczy token ze źródła Lua wraz z numerem linii do czytelnych komunikatów błędów.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    // Literały i identyfikatory
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),

    // Słowa kluczowe Lua 5.4
    And,
    Break,
    Do,
    Else,
    ElseIf,
    End,
    False,
    For,
    Function,
    If,
    In,
    Local,
    Nil,
    Not,
    Or,
    Repeat,
    Return,
    Then,
    True,
    Until,
    While,

    // Operatory i interpunkcja
    Plus,
    Minus,
    Star,
    Slash,
    FloorDiv,
    Percent,
    Caret,
    Hash,
    Amp,
    Pipe,
    Tilde,
    Shl,
    Shr,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Colon,
    Comma,
    Dot,
    DotDot,
    DotDotDot,
    Eof,
}

/// Tokenizuje kod źródłowy Lua na strumień tokenów zakończony `TokenKind::Eof`.
pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut tokens = Vec::new();

    // Pomiń opcjonalny shebang na początku pliku
    if bytes.starts_with(b"#!") {
        while i < len && bytes[i] != b'\n' {
            i += 1;
        }
    }

    while i < len {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | 0x0C => {
                i += 1;
            }
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                if let Some(eq_count) = check_long_bracket(bytes, i) {
                    let (_, next) = read_long_string(bytes, i, eq_count, &mut line)?;
                    i = next;
                } else {
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
            }
            b'"' | b'\'' => {
                let start_line = line;
                let (s, next) = read_short_string(bytes, i, b, &mut line)?;
                tokens.push(Token {
                    kind: TokenKind::Str(s),
                    line: start_line,
                });
                i = next;
            }
            b'[' if check_long_bracket(bytes, i).is_some() => {
                let start_line = line;
                let eq_count = check_long_bracket(bytes, i).unwrap_or(0);
                let (s, next) = read_long_string(bytes, i, eq_count, &mut line)?;
                tokens.push(Token {
                    kind: TokenKind::Str(s),
                    line: start_line,
                });
                i = next;
            }
            b'0'..=b'9' => {
                let (kind, next) = read_number(bytes, i, line)?;
                tokens.push(Token { kind, line });
                i = next;
            }
            b'.' if i + 1 < len && bytes[i + 1].is_ascii_digit() => {
                let (kind, next) = read_number(bytes, i, line)?;
                tokens.push(Token { kind, line });
                i = next;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &source[start..i];
                let kind = keyword_or_ident(word);
                tokens.push(Token { kind, line });
            }
            _ => {
                let (kind, step) = read_punctuation(bytes, i, line)?;
                tokens.push(Token { kind, line });
                i += step;
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
    });
    Ok(tokens)
}

fn keyword_or_ident(word: &str) -> TokenKind {
    match word {
        "and" => TokenKind::And,
        "break" => TokenKind::Break,
        "do" => TokenKind::Do,
        "else" => TokenKind::Else,
        "elseif" => TokenKind::ElseIf,
        "end" => TokenKind::End,
        "false" => TokenKind::False,
        "for" => TokenKind::For,
        "function" => TokenKind::Function,
        "if" => TokenKind::If,
        "in" => TokenKind::In,
        "local" => TokenKind::Local,
        "nil" => TokenKind::Nil,
        "not" => TokenKind::Not,
        "or" => TokenKind::Or,
        "repeat" => TokenKind::Repeat,
        "return" => TokenKind::Return,
        "then" => TokenKind::Then,
        "true" => TokenKind::True,
        "until" => TokenKind::Until,
        "while" => TokenKind::While,
        _ => TokenKind::Ident(word.to_string()),
    }
}

fn check_long_bracket(bytes: &[u8], i: usize) -> Option<usize> {
    if i >= bytes.len() || bytes[i] != b'[' {
        return None;
    }
    let mut j = i + 1;
    let mut eqs = 0usize;
    while j < bytes.len() && bytes[j] == b'=' {
        eqs += 1;
        j += 1;
    }
    (j < bytes.len() && bytes[j] == b'[').then_some(eqs)
}

fn read_long_string(
    bytes: &[u8],
    start: usize,
    eq_count: usize,
    line: &mut u32,
) -> Result<(String, usize), String> {
    let mut i = start + 2 + eq_count;
    if i < bytes.len() && bytes[i] == b'\r' {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'\n' {
        *line += 1;
        i += 1;
    }
    let content_start = i;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            *line += 1;
            i += 1;
            continue;
        }
        if bytes[i] == b']' {
            let mut j = i + 1;
            let mut eqs = 0usize;
            while j < bytes.len() && bytes[j] == b'=' {
                eqs += 1;
                j += 1;
            }
            if eqs == eq_count && j < bytes.len() && bytes[j] == b']' {
                let s = String::from_utf8_lossy(&bytes[content_start..i]).into_owned();
                return Ok((s, j + 1));
            }
        }
        i += 1;
    }
    Err(format!("line {}: unterminated long string/comment", *line))
}

fn read_short_string(
    bytes: &[u8],
    start: usize,
    quote: u8,
    line: &mut u32,
) -> Result<(String, usize), String> {
    let mut out = Vec::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == quote {
            let s = String::from_utf8_lossy(&out).into_owned();
            return Ok((s, i + 1));
        }
        if b == b'\n' || b == b'\r' {
            return Err(format!("line {}: unterminated string literal", *line));
        }
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return Err(format!("line {}: unterminated escape sequence", *line));
            }
            match bytes[i] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'\'' => out.push(b'\''),
                b'0'..=b'9' => {
                    let mut val = (bytes[i] - b'0') as u32;
                    for _ in 0..2 {
                        if i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                            i += 1;
                            val = val * 10 + (bytes[i] - b'0') as u32;
                        } else {
                            break;
                        }
                    }
                    out.push((val & 0xFF) as u8);
                }
                b'x' if i + 2 < bytes.len() => {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("00");
                    let val = u8::from_str_radix(hex, 16)
                        .map_err(|_| format!("line {}: invalid hex escape", *line))?;
                    out.push(val);
                    i += 2;
                }
                b'\n' => {
                    *line += 1;
                    out.push(b'\n');
                }
                other => out.push(other),
            }
            i += 1;
            continue;
        }
        out.push(b);
        i += 1;
    }
    Err(format!("line {}: unterminated string literal", *line))
}

fn read_number(bytes: &[u8], start: usize, line: u32) -> Result<(TokenKind, usize), String> {
    let mut i = start;
    if i + 1 < bytes.len() && bytes[i] == b'0' && matches!(bytes[i + 1], b'x' | b'X') {
        i += 2;
        let hex_start = i;
        while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
            i += 1;
        }
        let s = std::str::from_utf8(&bytes[hex_start..i]).unwrap_or("");
        let val = i64::from_str_radix(s, 16)
            .map_err(|_| format!("line {}: invalid hex number", line))?;
        return Ok((TokenKind::Int(val), i));
    }

    let mut is_float = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' && (i + 1 >= bytes.len() || bytes[i + 1] != b'.') {
        is_float = true;
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        is_float = true;
        i += 1;
        if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    let slice = std::str::from_utf8(&bytes[start..i]).unwrap_or("");
    if is_float {
        let v: f64 = slice
            .parse()
            .map_err(|_| format!("line {}: invalid float literal '{}'", line, slice))?;
        Ok((TokenKind::Float(v), i))
    } else if let Ok(v) = slice.parse::<i64>() {
        Ok((TokenKind::Int(v), i))
    } else {
        let v: f64 = slice
            .parse()
            .map_err(|_| format!("line {}: invalid number literal '{}'", line, slice))?;
        Ok((TokenKind::Float(v), i))
    }
}

fn read_punctuation(bytes: &[u8], i: usize, line: u32) -> Result<(TokenKind, usize), String> {
    let b = bytes[i];
    let next = bytes.get(i + 1).copied().unwrap_or(0);
    let next2 = bytes.get(i + 2).copied().unwrap_or(0);
    let pair = match (b, next, next2) {
        (b'.', b'.', b'.') => return Ok((TokenKind::DotDotDot, 3)),
        (b'.', b'.', _) => return Ok((TokenKind::DotDot, 2)),
        (b'/', b'/', _) => return Ok((TokenKind::FloorDiv, 2)),
        (b'=', b'=', _) => return Ok((TokenKind::EqEq, 2)),
        (b'~', b'=', _) => return Ok((TokenKind::NotEq, 2)),
        (b'<', b'=', _) => return Ok((TokenKind::Le, 2)),
        (b'<', b'<', _) => return Ok((TokenKind::Shl, 2)),
        (b'>', b'=', _) => return Ok((TokenKind::Ge, 2)),
        (b'>', b'>', _) => return Ok((TokenKind::Shr, 2)),
        _ => b,
    };
    let kind = match pair {
        b'+' => TokenKind::Plus,
        b'-' => TokenKind::Minus,
        b'*' => TokenKind::Star,
        b'/' => TokenKind::Slash,
        b'%' => TokenKind::Percent,
        b'^' => TokenKind::Caret,
        b'#' => TokenKind::Hash,
        b'&' => TokenKind::Amp,
        b'|' => TokenKind::Pipe,
        b'~' => TokenKind::Tilde,
        b'<' => TokenKind::Lt,
        b'>' => TokenKind::Gt,
        b'=' => TokenKind::Eq,
        b'(' => TokenKind::LParen,
        b')' => TokenKind::RParen,
        b'{' => TokenKind::LBrace,
        b'}' => TokenKind::RBrace,
        b'[' => TokenKind::LBracket,
        b']' => TokenKind::RBracket,
        b';' => TokenKind::Semi,
        b':' => TokenKind::Colon,
        b',' => TokenKind::Comma,
        b'.' => TokenKind::Dot,
        other => {
            return Err(format!(
                "line {}: unexpected character '{}'",
                line, other as char
            ));
        }
    };
    Ok((kind, 1))
}
