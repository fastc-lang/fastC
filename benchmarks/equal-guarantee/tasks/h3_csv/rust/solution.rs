/// Split the CSV record `line` into fields (see the task). Clear `out` and
/// `lens`; push the fields' contents back to back onto `out` and each
/// field's length onto `lens`; return the number of fields, or -1 if the
/// record is invalid (`out` and `lens` are then unspecified).
pub fn csv_split(line: &[u8], out: &mut Vec<u8>, lens: &mut Vec<usize>) -> i64 {
    out.clear();
    lens.clear();
    // 0: at the start of a field, 1: in an unquoted field, 2: in a quoted
    // field, 3: just after a quote inside a quoted field.
    let mut st = 0u8;
    let mut start = 0usize;
    for &c in line {
        match st {
            0 | 1 => {
                if c == b',' {
                    lens.push(out.len() - start);
                    start = out.len();
                    st = 0;
                } else if c == b'"' {
                    if st == 1 {
                        return -1;
                    }
                    st = 2;
                } else {
                    out.push(c);
                    st = 1;
                }
            }
            2 => {
                if c == b'"' {
                    st = 3;
                } else {
                    out.push(c);
                }
            }
            _ => {
                if c == b'"' {
                    out.push(b'"');
                    st = 2;
                } else if c == b',' {
                    lens.push(out.len() - start);
                    start = out.len();
                    st = 0;
                } else {
                    return -1;
                }
            }
        }
    }
    if st == 2 {
        return -1;
    }
    lens.push(out.len() - start);
    lens.len() as i64
}
