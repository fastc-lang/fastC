# Work-order telemetry

Unreleased. To measure repairs, give each work order a unique opaque ID.
Reuse it across attempts at the same gate and level.

```bash
fastc verify --level V3 --work-order wo-42
# After a repair, optionally include usage since the previous attempt.
fastc verify --level V3 --work-order wo-42 --input-tokens 850 --output-tokens 120 --turns 2 --cost-usd-micros 3100
fastc report
fastc report --output-format json
```

Each completed [verify](agents.md) invocation with `--work-order` records
one attempt. The first failed step determines its outcome. A passing run
means the selected checks passed at the requested settings. Warnings alone
do not count as failures. A recording error prints a warning and preserves
the gate's exit status. Without a work order, verify records nothing.

## Harnesses and MCP clients

A client running its own gates can record the result directly, once per
attempt. Skip this step if verify already recorded it.

```bash
fastc record --work-order wo-43 --outcome spec-gate --duration-ms 900 --turns 1
fastc record --work-order wo-43 --outcome pass --duration-ms 750 --turns 2
```

Use `pass`, `type-error`, `disproved`, `spec-gate`, `lint`, or the broader
`check`, `prove`, `build`, `test`, `run`, `other` if the precise failure is
unknown. For example, a proof timeout alone does not establish a disproof.
A failed record command returns nonzero. Results supplied by clients are
self-reported and confer no verification or approval.

## Storage and export

All three commands accept `--telemetry-file FILE`. The default is
`.fastc/telemetry.jsonl` under the project root or current directory outside
a project. Use one shared local file across worktrees to combine orders.
Writers lock it during append. Serialize attempts within each order.
Delete the file to reset. Telemetry makes no network requests.

Each line is a JSON object. For example, a single successful attempt could produce

```json
{"schema":"fastc.telemetry.v1","work_order":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","finished_unix_ms":1700000000123,"duration_ms":123,"outcome":"pass","usage":{"input_tokens":null,"output_tokens":null,"cost_usd_micros":0,"turns":1}}
```

Outcomes use underscores in JSON. The ID is the lowercase SHA-256 digest
of the supplied UTF-8 string. The log omits paths, source, prompts,
diagnostics and raw IDs. Digests are linkable and guessable for predictable
IDs. Use random IDs and review timing and usage before sharing.

`fastc report --output-format json` exports `fastc.report.v1` with an
`orders` object keyed by digest in sorted order. Each entry contains

- `attempts` and `rework` (every attempt after the first, including reruns).
- `failures` with counts by observed failure kind.
- `time_to_green_ms` from the first attempt's start through the first
  pass in file order, including time between attempts. It is null until
  a pass. This uses the wall clock, with negative differences clamped to zero.
- `usage` with sums of supplied nonnegative integers only. Missing metrics
  remain null if never supplied. Partial coverage yields partial totals.
  One million cost units equal one US dollar.

Missing files give an empty report. Invalid records stop reporting with
a line number.

## Benchmark reuse

```bash
python3 benchmarks/agent-harness/harness.py --fastc target/debug/fastc stats results.csv --telemetry-file cells.jsonl
fastc report --telemetry-file cells.jsonl
```

Use a new destination. Each independent CSV row becomes a fresh order
numbered from one within this export. Duration is agent wall time and
failure is the first failed grading stage. The CSV cannot reconstruct
intermediate retries. Only reported costs are imported.
