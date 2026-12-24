/// Split the CSV record `line` into fields (see the task). Clear `out` and
/// `lens`; push the fields' contents back to back onto `out` and each
/// field's length onto `lens`; return the number of fields, or -1 if the
/// record is invalid (`out` and `lens` are then unspecified).
pub fn csv_split(line: &[u8], out: &mut Vec<u8>, lens: &mut Vec<usize>) -> i64 {
    let _ = (line, out, lens);
    -1
}
