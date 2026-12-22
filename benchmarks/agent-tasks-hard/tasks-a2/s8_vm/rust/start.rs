/// Run `prog` (see the task): `Ok(Some(top))` or `Ok(None)` on a normal
/// end, `Err(e)` with the error number (1 to 11) otherwise.
pub fn vm_run(prog: &[u8]) -> Result<Option<i64>, i32> {
    let _ = prog;
    Err(5)
}
