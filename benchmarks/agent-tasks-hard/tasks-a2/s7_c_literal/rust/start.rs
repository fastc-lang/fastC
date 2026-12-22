/// The value and type (0 int, 1 unsigned int, 2 long, 3 unsigned long,
/// 4 long long, 5 unsigned long long) of the C integer constant `s`, or
/// `None` (see the task).
pub fn c_int_literal(s: &[u8]) -> Option<(u64, i32)> {
    let _ = s;
    None
}
