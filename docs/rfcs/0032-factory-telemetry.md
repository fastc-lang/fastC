# RFC 0032: Local work-order telemetry

- Discussion [#265](https://github.com/fastc-lang/fastC/issues/265)
- Status draft

## Motivation and design

An agent may repair a failed gate several times. Today a coordinator
must retain transcripts or invent a separate log to measure that work.
Add opt-in recording to `verify`, an explicit `record` command for harnesses,
and a read-only `report`. The [CLI reference](../../documentation/docs/cli/telemetry.md)
specifies the flags, outcomes, privacy boundary, v1 schemas and aggregation.
A work order spans attempts at one gate. A caller supplies its ID so
parallel workers can share a file without disclosing their project paths.

## Verification and fit with DIRECTION.md

A result is an observation. Neither verification nor the spec gate reads
it. No proof, capability or runtime check changes. Separate unknown usage
from zero to keep cost measurements honest. Machine consumers get a
deterministic JSON summary of a fixed log.

## Compatibility, cost and alternatives

Additive in the next minor. Existing invocations keep their output.
Recording costs one locked local append per completed attempt. Reporting
scans the log once and keeps counters per order. A central collector would
require network access and a retention policy. Keeping telemetry only in
benchmarks would exclude ordinary projects.

## Open question

Should a future MCP extension allow clients to attach usage directly?
