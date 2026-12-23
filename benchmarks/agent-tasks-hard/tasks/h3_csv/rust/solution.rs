pub fn csv_split(line: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut fields = Vec::new();
    let n = line.len();
    let mut i = 0;
    loop {
        let mut f = Vec::new();
        if i < n && line[i] == b'"' {
            i += 1;
            loop {
                if i >= n {
                    return None;
                }
                if line[i] == b'"' {
                    if i + 1 < n && line[i + 1] == b'"' {
                        f.push(b'"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                f.push(line[i]);
                i += 1;
            }
            fields.push(f);
            if i == n {
                return Some(fields);
            }
            if line[i] != b',' {
                return None;
            }
            i += 1;
        } else {
            while i < n && line[i] != b',' {
                if line[i] == b'"' {
                    return None;
                }
                f.push(line[i]);
                i += 1;
            }
            fields.push(f);
            if i == n {
                return Some(fields);
            }
            i += 1;
        }
    }
}
