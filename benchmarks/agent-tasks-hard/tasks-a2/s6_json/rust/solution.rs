struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }
    fn digits(&mut self) -> bool {
        let s = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i > s
    }
    fn utf8(&mut self) -> bool {
        let b = &self.b[self.i..];
        let (need, lo, hi) = match b[0] {
            0x00..=0x7F => {
                self.i += 1;
                return true;
            }
            0xC2..=0xDF => (1, 0x80, 0xBF),
            0xE0 => (2, 0xA0, 0xBF),
            0xE1..=0xEC | 0xEE | 0xEF => (2, 0x80, 0xBF),
            0xED => (2, 0x80, 0x9F),
            0xF0 => (3, 0x90, 0xBF),
            0xF1..=0xF3 => (3, 0x80, 0xBF),
            0xF4 => (3, 0x80, 0x8F),
            _ => return false,
        };
        if b.len() <= need || !(lo..=hi).contains(&b[1]) || !b[2..=need].iter().all(|c| (0x80..=0xBF).contains(c)) {
            return false;
        }
        self.i += need + 1;
        true
    }
    fn string(&mut self) -> bool {
        self.i += 1;
        loop {
            match self.peek() {
                None => return false,
                Some(b'"') => {
                    self.i += 1;
                    return true;
                }
                Some(c) if c < 0x20 => return false,
                Some(b'\\') => {
                    self.i += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.i += 1,
                        Some(b'u') => {
                            let h = self.b.get(self.i + 1..self.i + 5);
                            if !h.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) {
                                return false;
                            }
                            self.i += 5;
                        }
                        _ => return false,
                    }
                }
                Some(_) => {
                    if !self.utf8() {
                        return false;
                    }
                }
            }
        }
    }
    fn number(&mut self) -> bool {
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return false,
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if !self.digits() {
                return false;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !self.digits() {
                return false;
            }
        }
        true
    }
    fn value(&mut self, depth: usize) -> bool {
        match self.peek() {
            Some(c @ (b'{' | b'[')) => {
                if depth + 1 > 64 {
                    return false;
                }
                let close = if c == b'{' { b'}' } else { b']' };
                self.i += 1;
                self.ws();
                if self.peek() == Some(close) {
                    self.i += 1;
                    return true;
                }
                loop {
                    if c == b'{' {
                        if self.peek() != Some(b'"') || !self.string() {
                            return false;
                        }
                        self.ws();
                        if self.peek() != Some(b':') {
                            return false;
                        }
                        self.i += 1;
                        self.ws();
                    }
                    if !self.value(depth + 1) {
                        return false;
                    }
                    self.ws();
                    match self.peek() {
                        Some(x) if x == close => {
                            self.i += 1;
                            return true;
                        }
                        Some(b',') => {
                            self.i += 1;
                            self.ws();
                        }
                        _ => return false,
                    }
                }
            }
            Some(b'"') => self.string(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for w in [&b"true"[..], b"false", b"null"] {
                    if self.b[self.i..].starts_with(w) {
                        self.i += w.len();
                        return true;
                    }
                }
                false
            }
        }
    }
}

pub fn json_valid(s: &[u8]) -> bool {
    let mut p = P { b: s, i: 0 };
    p.ws();
    if !p.value(0) {
        return false;
    }
    p.ws();
    p.i == s.len()
}
