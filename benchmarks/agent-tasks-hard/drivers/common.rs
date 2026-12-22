// Shared by the hidden Rust drivers of benchmarks/agent-tasks-hard. Reads
// one case per line from stdin; fields are separated by one space; byte
// strings are hex ("-" for empty). Not shown to the agent.
#![allow(dead_code)]
use std::io::{BufRead, Write};

fn hd_hex(t: &str) -> Vec<u8> {
    if t == "-" {
        return Vec::new();
    }
    (0..t.len() / 2).map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hd_put_hex(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".to_string();
    }
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn hd_lines() -> Vec<String> {
    std::io::stdin().lock().lines().map(|l| l.unwrap()).collect()
}

fn hd_out() -> std::io::BufWriter<std::io::StdoutLock<'static>> {
    std::io::BufWriter::new(std::io::stdout().lock())
}
