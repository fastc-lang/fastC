#[derive(PartialEq, Clone, Copy)]
enum S { Size0, Size, Ext, SizeLf, Data, DataCr, DataLf, Tline0, Tline, TlineLf, EndLf, Done, Err }

pub struct Dechunker {
    limit: u64,
    st: S,
    size: u64,
    left: u64,
    total: u64,
    trailer: u64,
}

impl Dechunker {
    pub fn new(limit: u64) -> Dechunker {
        Dechunker { limit, st: S::Size0, size: 0, left: 0, total: 0, trailer: 0 }
    }

    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> i32 {
        for &c in input {
            if self.st == S::Err {
                break;
            }
            let h = (c as char).to_digit(16).map(u64::from);
            self.st = match self.st {
                S::Size0 => match h { Some(v) => { self.size = v; S::Size } None => S::Err },
                S::Size => match (h, c) {
                    (Some(v), _) => { self.size = self.size * 16 + v; if self.size > 0x7FFF_FFFF { S::Err } else { S::Size } }
                    (None, b';') => S::Ext,
                    (None, b'\r') => S::SizeLf,
                    _ => S::Err,
                },
                S::Ext => match c { b'\r' => S::SizeLf, b'\n' => S::Err, _ => S::Ext },
                S::SizeLf => {
                    if c != b'\n' { S::Err }
                    else if self.size == 0 { S::Tline0 }
                    else if self.size > self.limit - self.total { S::Err }
                    else { self.left = self.size; S::Data }
                }
                S::Data => {
                    out.push(c);
                    self.total += 1;
                    self.left -= 1;
                    if self.left == 0 { S::DataCr } else { S::Data }
                }
                S::DataCr => if c == b'\r' { S::DataLf } else { S::Err },
                S::DataLf => if c == b'\n' { S::Size0 } else { S::Err },
                S::Tline0 => match c {
                    b'\r' => S::EndLf,
                    b'\n' => S::Err,
                    _ => { self.trailer += 1; if self.trailer > 4096 { S::Err } else { S::Tline } }
                },
                S::Tline => match c {
                    b'\r' => S::TlineLf,
                    b'\n' => S::Err,
                    _ => { self.trailer += 1; if self.trailer > 4096 { S::Err } else { S::Tline } }
                },
                S::TlineLf => if c == b'\n' { S::Tline0 } else { S::Err },
                S::EndLf => if c == b'\n' { S::Done } else { S::Err },
                S::Done | S::Err => S::Err,
            };
        }
        match self.st { S::Err => -1, S::Done => 1, _ => 0 }
    }
}
