//! Local, opt-in factory telemetry. Only closed enums, a digest and numbers
//! cross the recording boundary. Never serialize a verify report here.
use fastc::verify_all::Outcome;
use miette::{IntoDiagnostic, Result, miette};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(clap::Args)]
pub struct Log {
    /// Local JSONL file (default .fastc/telemetry.jsonl at project root or cwd)
    #[arg(long)]
    telemetry_file: Option<PathBuf>,
}

#[derive(Default, clap::Args, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    #[arg(long, requires = "work_order")]
    input_tokens: Option<u64>,
    #[arg(long, requires = "work_order")]
    output_tokens: Option<u64>,
    #[arg(long, requires = "work_order")]
    cost_usd_micros: Option<u64>,
    #[arg(long, requires = "work_order")]
    turns: Option<u64>,
}

#[derive(Serialize, Deserialize)]
enum Schema {
    #[serde(rename = "fastc.telemetry.v1")]
    V1,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    schema: Schema,
    work_order: String,
    finished_unix_ms: u64,
    duration_ms: u64,
    outcome: Outcome,
    usage: Usage,
}

#[derive(Default, Serialize)]
struct Summary {
    attempts: u64,
    rework: u64,
    failures: BTreeMap<Outcome, u64>,
    time_to_green_ms: Option<u64>,
    usage: Usage,
    #[serde(skip)]
    started: u64,
}

impl Summary {
    fn add(&mut self, a: Attempt) -> Result<()> {
        if self.attempts == 0 {
            self.started = a.finished_unix_ms.saturating_sub(a.duration_ms);
        } else {
            self.rework += 1;
        }
        self.attempts += 1;
        if a.outcome == Outcome::Pass {
            self.time_to_green_ms
                .get_or_insert(a.finished_unix_ms.saturating_sub(self.started));
        } else {
            *self.failures.entry(a.outcome).or_default() += 1;
        }
        let total = &mut self.usage;
        for (sum, value) in [
            (&mut total.input_tokens, a.usage.input_tokens),
            (&mut total.output_tokens, a.usage.output_tokens),
            (&mut total.turns, a.usage.turns),
            (&mut total.cost_usd_micros, a.usage.cost_usd_micros),
        ] {
            if let Some(n) = value {
                *sum = Some(
                    sum.unwrap_or_default()
                        .checked_add(n)
                        .ok_or_else(|| miette!("telemetry usage overflow"))?,
                );
            }
        }
        Ok(())
    }
}

impl Log {
    fn path(&self) -> PathBuf {
        self.telemetry_file.clone().unwrap_or_else(|| {
            super::current_project_root()
                .unwrap_or_default()
                .join(".fastc/telemetry.jsonl")
        })
    }

    pub fn append(&self, id: &str, outcome: Outcome, duration_ms: u64, usage: Usage) -> Result<()> {
        if id.trim().is_empty() {
            return Err(miette!("empty work order"));
        }
        let attempt = Attempt {
            schema: Schema::V1,
            work_order: fastc::bundle::sha256_hex(id.as_bytes()),
            finished_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .into_diagnostic()?
                .as_millis() as u64,
            duration_ms,
            outcome,
            usage,
        };
        let mut line = serde_json::to_vec(&attempt).into_diagnostic()?;
        line.push(b'\n');
        let path = self.path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).into_diagnostic()?;
        }
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .into_diagnostic()?;
        file.lock().into_diagnostic()?;
        file.write_all(&line).into_diagnostic()
    }

    fn read(&self) -> Result<BTreeMap<String, Summary>> {
        let mut orders = BTreeMap::<String, Summary>::new();
        let file = match File::open(self.path()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(orders),
            other => other.into_diagnostic()?,
        };
        file.lock_shared().into_diagnostic()?;
        for (i, line) in BufReader::new(file).lines().enumerate() {
            let invalid = || miette!("invalid telemetry at line {}", i + 1);
            let mut a: Attempt =
                serde_json::from_str(&line.into_diagnostic()?).map_err(|_| invalid())?;
            if a.work_order.len() != 64 || !a.work_order.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            orders
                .entry(std::mem::take(&mut a.work_order))
                .or_default()
                .add(a)?;
        }
        Ok(orders)
    }

    pub fn report(&self, json: bool) -> Result<()> {
        let orders = self.read()?;
        if json {
            println!(
                "{}",
                serde_json::json!({"schema":"fastc.report.v1","orders":orders})
            );
        } else if orders.is_empty() {
            println!("No recorded attempts.");
        } else {
            let show = |n: Option<u64>| n.map_or_else(|| "-".into(), |v| v.to_string());
            for (id, s) in orders {
                let u = s.usage;
                println!(
                    "{id} attempts={} rework={} failures={} time_to_green_ms={} input_tokens={} output_tokens={} turns={} cost_usd_micros={}",
                    s.attempts,
                    s.rework,
                    serde_json::json!(s.failures),
                    show(s.time_to_green_ms),
                    show(u.input_tokens),
                    show(u.output_tokens),
                    show(u.turns),
                    show(u.cost_usd_micros)
                );
            }
        }
        Ok(())
    }
}
