pub fn vm_run(prog: &[u8]) -> Result<Option<i64>, i32> {
    let n = prog.len();
    let mut st: Vec<i64> = Vec::new();
    let mut regs = [0i64; 16];
    let mut calls: Vec<usize> = Vec::new();
    let mut pc = 0usize;
    let mut steps = 0u32;
    loop {
        if pc == n {
            break;
        }
        if steps == 100_000 {
            return Err(11);
        }
        steps += 1;
        let op = prog[pc];
        let il = match op {
            0x01 | 0x30 | 0x31 | 0x40 | 0x41 => 1,
            0x02 => 8,
            0x50 => 2,
            0x10..=0x15 | 0x20..=0x23 | 0x51 | 0xFF => 0,
            _ => return Err(5),
        };
        if il > n - pc - 1 {
            return Err(6);
        }
        let imm = &prog[pc + 1..pc + 1 + il];
        let mut next = pc + 1 + il;
        let pops = match op {
            0x10..=0x14 | 0x21 | 0x23 => 2,
            0x15 | 0x20 | 0x22 | 0x31 | 0x41 => 1,
            _ => 0,
        };
        if st.len() < pops {
            return Err(1);
        }
        let push = |st: &mut Vec<i64>, v: i64| if st.len() == 256 { Err(2) } else { st.push(v); Ok(()) };
        match op {
            0x01 => push(&mut st, imm[0] as i8 as i64)?,
            0x02 => push(&mut st, i64::from_le_bytes(imm.try_into().unwrap()))?,
            0x10..=0x14 => {
                let b = st.pop().unwrap();
                let a = st.pop().unwrap();
                if (op == 0x13 || op == 0x14) && b == 0 {
                    return Err(4);
                }
                let r = match op {
                    0x10 => a.checked_add(b),
                    0x11 => a.checked_sub(b),
                    0x12 => a.checked_mul(b),
                    0x13 => a.checked_div(b),
                    _ => Some(a.wrapping_rem(b)),
                };
                st.push(r.ok_or(3)?);
            }
            0x15 => {
                let a = st.pop().unwrap();
                st.push(a.checked_neg().ok_or(3)?);
            }
            0x20 => {
                let t = *st.last().unwrap();
                push(&mut st, t)?;
            }
            0x21 => {
                let l = st.len();
                st.swap(l - 1, l - 2);
            }
            0x22 => {
                st.pop();
            }
            0x23 => {
                let t = st[st.len() - 2];
                push(&mut st, t)?;
            }
            0x30 | 0x31 => {
                let take = op == 0x30 || st.pop().unwrap() == 0;
                if take {
                    let t = next as i64 + imm[0] as i8 as i64;
                    if t < 0 || t as usize > n {
                        return Err(7);
                    }
                    next = t as usize;
                }
            }
            0x40 => {
                if imm[0] >= 16 {
                    return Err(8);
                }
                push(&mut st, regs[imm[0] as usize])?;
            }
            0x41 => {
                if imm[0] >= 16 {
                    return Err(8);
                }
                regs[imm[0] as usize] = st.pop().unwrap();
            }
            0x50 => {
                let t = next as i64 + i16::from_le_bytes([imm[0], imm[1]]) as i64;
                if t < 0 || t as usize > n {
                    return Err(7);
                }
                if calls.len() == 32 {
                    return Err(9);
                }
                calls.push(next);
                next = t as usize;
            }
            0x51 => next = calls.pop().ok_or(10)?,
            _ => break, // 0xFF
        }
        pc = next;
    }
    Ok(st.last().copied())
}
