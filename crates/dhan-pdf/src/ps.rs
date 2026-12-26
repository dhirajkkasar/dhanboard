//! The PostScript-like syntax of content streams and `CMap`s, read token by token as
//! pdfminer.six's `PSBaseParser` reads it, so numbers, strings and names come out the same.

/// One value on the operand stack.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Obj {
    Int(i64),
    Real(f64),
    Bool(bool),
    /// A name, `/Name`, with `#xx` escapes resolved.
    Name(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<Obj>),
    Dict(Vec<(Vec<u8>, Obj)>),
    /// An operator, or any other bare word.
    Keyword(Vec<u8>),
    /// An inline image, its data skipped.
    Inline,
}

impl Obj {
    /// Python's `float()` of an operand: numbers only.
    pub(crate) fn num(&self) -> Option<f64> {
        match self {
            #[allow(clippy::cast_precision_loss)] // operands are far within 2^53
            Obj::Int(i) => Some(*i as f64),
            Obj::Real(r) => Some(*r),
            Obj::Bool(b) => Some(f64::from(u8::from(*b))),
            // `float(b"1.5")` reads bytes as text.
            Obj::Str(s) => std::str::from_utf8(s).ok()?.trim().parse().ok(),
            _ => None,
        }
    }
}

/// The most items kept in one array or dictionary.
const MAX_ITEMS: usize = 1 << 20;

/// A token: a value, or the punctuation that builds arrays and dictionaries.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Value(Obj),
    Open(Kind),
    Close(Kind),
}

/// Python's `bytes.isspace()` and the `\s` of a bytes pattern.
fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Where a name or a keyword ends.
fn ends_word(b: u8) -> bool {
    space(b) || b"#/%[]()<>{}".contains(&b)
}

/// Reads tokens from one buffer.
pub(crate) struct Lexer<'a> {
    buf: &'a [u8],
    pos: usize,
    inline: bool,
    pending: Option<(usize, Obj)>,
    /// For a Type 1 font header: each `put`, at any depth, with its two operands.
    puts: Option<Vec<(Obj, Obj)>>,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Lexer<'a> {
        Lexer {
            buf,
            pos: 0,
            inline: false,
            pending: None,
            puts: None,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    /// The next token and where it began, or `None` at the end.
    fn token(&mut self) -> Option<(usize, Token)> {
        loop {
            while self.peek().is_some_and(space) {
                self.pos += 1;
            }
            let start = self.pos;
            let c = self.peek()?;
            self.pos += 1;
            let token = match c {
                b'%' => {
                    while self.peek().is_some_and(|b| b != b'\r' && b != b'\n') {
                        self.pos += 1;
                    }
                    continue;
                }
                b'/' => Token::Value(Obj::Name(self.name())),
                b'-' | b'+' | b'0'..=b'9' => match self.number(c) {
                    Some(obj) => Token::Value(obj),
                    None => continue,
                },
                b'.' => match self.float(vec![b'.']) {
                    Some(obj) => Token::Value(obj),
                    None => continue,
                },
                b'(' => Token::Value(Obj::Str(self.string())),
                b'<' => {
                    if self.peek() == Some(b'<') {
                        self.pos += 1;
                        Token::Open(Kind::Dict)
                    } else {
                        Token::Value(Obj::Str(self.hex()))
                    }
                }
                b'>' => {
                    if self.peek() == Some(b'>') {
                        self.pos += 1;
                        Token::Close(Kind::Dict)
                    } else {
                        continue;
                    }
                }
                b'[' => Token::Open(Kind::Array),
                b'{' => Token::Open(Kind::Proc),
                b']' => Token::Close(Kind::Array),
                b'}' => Token::Close(Kind::Proc),
                0 => continue,
                c if c.is_ascii_alphabetic() => {
                    let mut word = vec![c];
                    while let Some(b) = self.peek().filter(|b| !ends_word(*b)) {
                        word.push(b);
                        self.pos += 1;
                    }
                    match word.as_slice() {
                        b"true" => Token::Value(Obj::Bool(true)),
                        b"false" => Token::Value(Obj::Bool(false)),
                        _ => Token::Value(Obj::Keyword(word)),
                    }
                }
                // Any other byte is a keyword of its own, as `'` and `"` are.
                c => Token::Value(Obj::Keyword(vec![c])),
            };
            return Some((start, token));
        }
    }

    fn name(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(b) = self.peek() {
            if b == b'#' {
                self.pos += 1;
                let mut hex = String::new();
                while hex.len() < 2 && self.peek().is_some_and(|h| h.is_ascii_hexdigit()) {
                    hex.push(char::from(self.buf[self.pos]));
                    self.pos += 1;
                }
                if let Ok(v) = u8::from_str_radix(&hex, 16) {
                    out.push(v);
                }
                continue;
            }
            if ends_word(b) {
                break;
            }
            out.push(b);
            self.pos += 1;
        }
        out
    }

    fn digits(&mut self, into: &mut Vec<u8>) {
        while let Some(b) = self.peek().filter(u8::is_ascii_digit) {
            into.push(b);
            self.pos += 1;
        }
    }

    fn number(&mut self, first: u8) -> Option<Obj> {
        let mut text = vec![first];
        self.digits(&mut text);
        if self.peek() == Some(b'.') {
            self.pos += 1;
            text.push(b'.');
            return self.float(text);
        }
        // `int("-")` fails, and the token is dropped; a number past i64 is kept as a float,
        // which is how Python's big int then acts.
        let text = std::str::from_utf8(&text).ok()?;
        text.parse().ok().map(Obj::Int).or_else(|| {
            text.parse()
                .ok()
                .filter(|f: &f64| f.is_finite())
                .map(Obj::Real)
        })
    }

    fn float(&mut self, mut text: Vec<u8>) -> Option<Obj> {
        self.digits(&mut text);
        std::str::from_utf8(&text).ok()?.parse().ok().map(Obj::Real)
    }

    fn string(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut depth = 1;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'\\' => self.escape(&mut out),
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return out;
                    }
                    out.push(b);
                }
                b => out.push(b),
            }
        }
        out
    }

    fn escape(&mut self, out: &mut Vec<u8>) {
        let mut octal = 0u32;
        let mut n = 0;
        while n < 3 && self.peek().is_some_and(|b| (b'0'..=b'7').contains(&b)) {
            octal = octal * 8 + u32::from(self.buf[self.pos] - b'0');
            self.pos += 1;
            n += 1;
        }
        if n > 0 {
            // Python asserts the code is under 256; the low byte is the best reading.
            out.push(u8::try_from(octal & 0xFF).unwrap_or(0));
            return;
        }
        let Some(c) = self.peek() else { return };
        self.pos += 1;
        match c {
            b'b' => out.push(8),
            b't' => out.push(9),
            b'n' => out.push(10),
            b'f' => out.push(12),
            b'r' => {
                out.push(13);
            }
            b'(' | b')' | b'\\' => out.push(c),
            b'\r' if self.peek() == Some(b'\n') => self.pos += 1,
            // A line end after a backslash, or an unknown escape, adds nothing.
            _ => {}
        }
    }

    fn hex(&mut self) -> Vec<u8> {
        let mut digits = Vec::new();
        while let Some(b) = self.peek() {
            if space(b) {
                self.pos += 1;
            } else if b.is_ascii_hexdigit() {
                digits.push(b);
                self.pos += 1;
            } else {
                break;
            }
        }
        let value = |c: u8| {
            char::from(c)
                .to_digit(16)
                .map_or(0, |d| u8::try_from(d).unwrap_or(0))
        };
        digits
            .chunks(2)
            .map(|pair| match pair {
                [a, b] => value(*a) * 16 + value(*b),
                // A lone last digit is its own value, as Python's pattern reads it.
                [a] => value(*a),
                _ => 0,
            })
            .collect()
    }

    /// Skips an inline image's data, from three bytes after `ID` to its end marker and the
    /// space after it, as `PDFContentParser.get_inline_data` does.
    fn skip_inline(&mut self, from: usize, target: &[u8]) {
        let mut at = from.min(self.buf.len());
        let mut matched = 0;
        while at < self.buf.len() {
            let c = self.buf[at];
            at += 1;
            if matched == 0 {
                if c == target[0] {
                    matched = 1;
                }
            } else if (matched >= target.len() && space(c))
                || (matched < target.len() && c == target[matched])
            {
                matched += 1;
                if matched > target.len() {
                    break;
                }
            } else {
                matched = 0;
            }
        }
        self.pos = at;
    }

    /// The next whole object, with arrays and dictionaries built, and where it began.
    ///
    /// An inline image (`BI` ... `ID` data `EI`) comes out as `Obj::Inline` followed by the
    /// keyword `EI`, which is what pdfminer's content parser hands its interpreter.
    pub(crate) fn next_object(&mut self) -> Option<(usize, Obj)> {
        if let Some(next) = self.pending.take() {
            return Some(next);
        }
        let mut stack: Vec<(usize, Vec<Obj>, Kind)> = Vec::new();
        loop {
            let (pos, token) = self.token()?;
            let finished = match token {
                Token::Value(Obj::Keyword(k)) if self.inline && k == b"BI" => {
                    stack.push((pos, Vec::new(), Kind::Inline));
                    continue;
                }
                Token::Value(Obj::Keyword(k))
                    if self.inline
                        && k == b"ID"
                        && matches!(stack.last(), Some((_, _, Kind::Inline))) =>
                {
                    let (_, items, _) = stack.pop().unwrap_or_default();
                    let ascii85 = inline_filter_is_ascii85(&items);
                    let target: &[u8] = if ascii85 { b"~>" } else { b"EI" };
                    self.skip_inline(pos + 3, target);
                    if !ascii85 {
                        self.pending = Some((pos, Obj::Keyword(b"EI".to_vec())));
                    }
                    Obj::Inline
                }
                Token::Value(Obj::Keyword(k)) if self.puts.is_some() && !stack.is_empty() => {
                    // Type1FontHeaderParser acts on `put` inside procedures and arrays too,
                    // and drops every other keyword.
                    if k == b"put"
                        && let Some(top) = stack.last_mut()
                        && top.1.len() >= 2
                    {
                        let value = top.1.pop().unwrap_or(Obj::Inline);
                        let key = top.1.pop().unwrap_or(Obj::Inline);
                        if let Some(puts) = self.puts.as_mut() {
                            puts.push((key, value));
                        }
                    }
                    continue;
                }
                Token::Value(obj) => obj,
                Token::Open(kind) => {
                    stack.push((pos, Vec::new(), kind));
                    continue;
                }
                Token::Close(kind) => {
                    // pdfminer ignores a close that does not match what is open.
                    if !stack.last().is_some_and(|top| top.2 == kind) {
                        continue;
                    }
                    let Some((_, items, kind)) = stack.pop() else {
                        continue;
                    };
                    match kind {
                        Kind::Dict => Obj::Dict(pairs(items)),
                        Kind::Array | Kind::Proc | Kind::Inline => Obj::Array(items),
                    }
                }
            };
            match stack.last_mut() {
                // A container past this size keeps only its first items.
                Some(top) if top.1.len() >= MAX_ITEMS => {}
                Some(top) => top.1.push(finished),
                None => return Some((pos, finished)),
            }
            // Deeply nested input is cut short rather than followed.
            if stack.len() > 64 {
                return None;
            }
        }
    }

    /// Every `put` in a Type 1 font header, with its key and value, as
    /// `Type1FontHeaderParser` sees them: inside containers from the containers, and at the
    /// top level from the operands before it.
    pub(crate) fn puts(data: &'a [u8]) -> Vec<(Obj, Obj)> {
        let mut lexer = Lexer::new(data);
        lexer.puts = Some(Vec::new());
        let mut stack: Vec<Obj> = Vec::new();
        while let Some((_, obj)) = lexer.next_object() {
            match obj {
                Obj::Keyword(k) if k == b"put" && stack.len() >= 2 => {
                    let value = stack.pop().unwrap_or(Obj::Inline);
                    let key = stack.pop().unwrap_or(Obj::Inline);
                    if let Some(puts) = lexer.puts.as_mut() {
                        puts.push((key, value));
                    }
                }
                Obj::Keyword(_) => {}
                other => {
                    if stack.len() >= 4096 {
                        stack.drain(..2048);
                    }
                    stack.push(other);
                }
            }
        }
        lexer.puts.unwrap_or_default()
    }

    /// Reads inline images (content streams have them; `CMap`s do not).
    pub(crate) fn with_inline_images(mut self) -> Lexer<'a> {
        self.inline = true;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Array,
    Dict,
    /// `{ ... }`, which pdfminer reads as a list.
    Proc,
    Inline,
}

fn pairs(items: Vec<Obj>) -> Vec<(Vec<u8>, Obj)> {
    let mut out = Vec::new();
    let mut it = items.into_iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if let Obj::Name(k) = k {
            out.push((k, v));
        }
    }
    out
}

/// Whether an inline image's `F` filter (its first, when a list) is ASCII85, which ends
/// its data at `~>` in place of `EI`.
fn inline_filter_is_ascii85(items: &[Obj]) -> bool {
    let mut it = items.iter();
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if matches!(k, Obj::Name(n) if n == b"F") {
            let first = match v {
                Obj::Array(a) => a.first(),
                other => Some(other),
            };
            return matches!(first, Some(Obj::Name(n)) if n == b"ASCII85Decode" || n == b"A85");
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &[u8]) -> Vec<Obj> {
        let mut lexer = Lexer::new(text);
        std::iter::from_fn(|| lexer.next_object().map(|o| o.1)).collect()
    }

    #[test]
    fn reads_as_pdfminer() {
        assert_eq!(
            all(b"1 -2.5 .5 +3 /F#201 (a\\(b\\)\\101) <41 4> [1 (x)] T* ' true"),
            vec![
                Obj::Int(1),
                Obj::Real(-2.5),
                Obj::Real(0.5),
                Obj::Int(3),
                Obj::Name(b"F 1".to_vec()),
                Obj::Str(b"a(b)A".to_vec()),
                Obj::Str(vec![0x41, 4]),
                Obj::Array(vec![Obj::Int(1), Obj::Str(b"x".to_vec())]),
                Obj::Keyword(b"T*".to_vec()),
                Obj::Keyword(b"'".to_vec()),
                Obj::Bool(true),
            ]
        );
    }
}
