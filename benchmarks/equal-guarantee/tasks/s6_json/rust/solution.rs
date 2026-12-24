//! Strict JSON validation in one pass over the input: a state machine with
//! an explicit stack of open containers (no recursion), so that every loop
//! is bounded by the input length.

// States.
const VALUE: u8 = 0; // a value is expected
const ARR_START: u8 = 1; // just after `[`: a value or `]`
const OBJ_START: u8 = 2; // just after `{`: a key or `}`
const OBJ_KEY: u8 = 3; // after `,` in an object: a key
const COLON: u8 = 4; // after a key: `:`
const AFTER: u8 = 5; // after a value: `,`, a closing bracket, or the end
const STR: u8 = 6; // inside a string
const ESC: u8 = 7; // after `\` in a string
const HEX: u8 = 8; // inside `\uXXXX` (rem hex digits left)
const UTF8: u8 = 9; // inside a multi-byte UTF-8 sequence (rem bytes left)
const N_MINUS: u8 = 10; // after `-`
const N_ZERO: u8 = 11; // after a leading `0`
const N_INT: u8 = 12; // in the integer digits
const N_DOT: u8 = 13; // after `.`
const N_FRAC: u8 = 14; // in the fraction digits
const N_E: u8 = 15; // after `e` / `E`
const N_ESIGN: u8 = 16; // after the exponent's sign
const N_EXP: u8 = 17; // in the exponent digits
const LIT: u8 = 18; // inside `true`, `false` or `null`

const MAX_DEPTH: usize = 64;
const WORDS: [&[u8]; 3] = [b"true", b"false", b"null"];

struct J {
    st: u8,
    key: bool, // the current string is an object key
    rem: u8,
    lo: u8,
    hi: u8,
    word: usize,
    pos: usize,
    stack: [u8; MAX_DEPTH], // b'[' or b'{' per open container
    depth: usize,
}

fn is_ws(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

impl J {
    fn top(&self) -> u8 {
        if self.depth == 0 { 0 } else { self.stack[self.depth - 1] }
    }

    fn push(&mut self, c: u8) -> bool {
        if self.depth == MAX_DEPTH {
            return false;
        }
        self.stack[self.depth] = c;
        self.depth += 1;
        true
    }

    /// The start of a value (`c` is not whitespace).
    fn value(&mut self, c: u8) -> bool {
        match c {
            b'[' => {
                self.st = ARR_START;
                self.push(c)
            }
            b'{' => {
                self.st = OBJ_START;
                self.push(c)
            }
            b'"' => {
                self.st = STR;
                self.key = false;
                true
            }
            b'-' => {
                self.st = N_MINUS;
                true
            }
            b'0' => {
                self.st = N_ZERO;
                true
            }
            b'1'..=b'9' => {
                self.st = N_INT;
                true
            }
            b't' | b'f' | b'n' => {
                self.st = LIT;
                self.word = if c == b't' { 0 } else if c == b'f' { 1 } else { 2 };
                self.pos = 1;
                true
            }
            _ => false,
        }
    }

    /// After a complete value.
    fn after(&mut self, c: u8) -> bool {
        self.st = AFTER;
        if is_ws(c) {
            return true;
        }
        let top = self.top();
        match c {
            b',' if top == b'[' => {
                self.st = VALUE;
                true
            }
            b',' if top == b'{' => {
                self.st = OBJ_KEY;
                true
            }
            b']' if top == b'[' => {
                self.depth -= 1;
                true
            }
            b'}' if top == b'{' => {
                self.depth -= 1;
                true
            }
            _ => false,
        }
    }

    fn step(&mut self, c: u8) -> bool {
        match self.st {
            VALUE => is_ws(c) || self.value(c),
            ARR_START => {
                if is_ws(c) {
                    true
                } else if c == b']' {
                    self.depth -= 1;
                    self.st = AFTER;
                    true
                } else {
                    self.value(c)
                }
            }
            OBJ_START | OBJ_KEY => {
                if is_ws(c) {
                    true
                } else if c == b'}' && self.st == OBJ_START {
                    self.depth -= 1;
                    self.st = AFTER;
                    true
                } else if c == b'"' {
                    self.st = STR;
                    self.key = true;
                    true
                } else {
                    false
                }
            }
            COLON => {
                if is_ws(c) {
                    true
                } else if c == b':' {
                    self.st = VALUE;
                    true
                } else {
                    false
                }
            }
            AFTER => self.after(c),
            STR => {
                if c == b'"' {
                    self.st = if self.key { COLON } else { AFTER };
                    true
                } else if c == b'\\' {
                    self.st = ESC;
                    true
                } else if c < 0x20 {
                    false
                } else if c < 0x80 {
                    true
                } else {
                    // A UTF-8 lead byte: how many continuation bytes, and the
                    // range of the first one (RFC 3629).
                    let (need, lo, hi) = match c {
                        0xC2..=0xDF => (1, 0x80, 0xBF),
                        0xE0 => (2, 0xA0, 0xBF),
                        0xE1..=0xEC | 0xEE | 0xEF => (2, 0x80, 0xBF),
                        0xED => (2, 0x80, 0x9F),
                        0xF0 => (3, 0x90, 0xBF),
                        0xF1..=0xF3 => (3, 0x80, 0xBF),
                        0xF4 => (3, 0x80, 0x8F),
                        _ => return false,
                    };
                    self.st = UTF8;
                    self.rem = need;
                    self.lo = lo;
                    self.hi = hi;
                    true
                }
            }
            UTF8 => {
                if c < self.lo || c > self.hi {
                    return false;
                }
                self.lo = 0x80;
                self.hi = 0xBF;
                self.rem -= 1;
                if self.rem == 0 {
                    self.st = STR;
                }
                true
            }
            ESC => match c {
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                    self.st = STR;
                    true
                }
                b'u' => {
                    self.st = HEX;
                    self.rem = 4;
                    true
                }
                _ => false,
            },
            HEX => {
                if !c.is_ascii_hexdigit() {
                    return false;
                }
                self.rem -= 1;
                if self.rem == 0 {
                    self.st = STR;
                }
                true
            }
            N_MINUS => match c {
                b'0' => {
                    self.st = N_ZERO;
                    true
                }
                b'1'..=b'9' => {
                    self.st = N_INT;
                    true
                }
                _ => false,
            },
            N_ZERO | N_INT => match c {
                b'0'..=b'9' if self.st == N_INT => true,
                b'.' => {
                    self.st = N_DOT;
                    true
                }
                b'e' | b'E' => {
                    self.st = N_E;
                    true
                }
                _ => self.after(c),
            },
            N_DOT => {
                self.st = N_FRAC;
                c.is_ascii_digit()
            }
            N_FRAC => match c {
                b'0'..=b'9' => true,
                b'e' | b'E' => {
                    self.st = N_E;
                    true
                }
                _ => self.after(c),
            },
            N_E => match c {
                b'+' | b'-' => {
                    self.st = N_ESIGN;
                    true
                }
                b'0'..=b'9' => {
                    self.st = N_EXP;
                    true
                }
                _ => false,
            },
            N_ESIGN => {
                self.st = N_EXP;
                c.is_ascii_digit()
            }
            N_EXP => {
                if c.is_ascii_digit() {
                    true
                } else {
                    self.after(c)
                }
            }
            _ => {
                // LIT
                let w = WORDS[self.word];
                if self.pos >= w.len() || c != w[self.pos] {
                    return false;
                }
                self.pos += 1;
                if self.pos == w.len() {
                    self.st = AFTER;
                }
                true
            }
        }
    }
}

/// Whether `s` is exactly one valid JSON text under the task's rules.
pub fn json_valid(s: &[u8]) -> bool {
    let mut j = J { st: VALUE, key: false, rem: 0, lo: 0, hi: 0, word: 0, pos: 0, stack: [0; MAX_DEPTH], depth: 0 };
    for &c in s {
        if !j.step(c) {
            return false;
        }
    }
    j.depth == 0 && matches!(j.st, AFTER | N_ZERO | N_INT | N_FRAC | N_EXP)
}
