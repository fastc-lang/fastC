<!-- Generated 2026-12-21T16:22:36Z -->
<!-- LLMs: claude-code=Claude Code (claude-opus-5-5); trials per cell: 10; max repairs: 2 -->
<!-- code tokens: o200k_base -->
<!-- compact answers: compiled natively (fastC 1.6) -->
<!-- compilers: current=/tmp/fcbase/fastc, compact=/tmp/fcnew_fastc -->
<!-- references: current=/tmp/skill-1.5.md, compact=/tmp/skill-1.6.md -->

| LLM | Task | Arm | Trials | First-try compile | First-try pass | Pass within repairs | Mean repairs | Code tokens (o200k, first answer) | Tokens per verified fn | Median time to pass (s) |
|---|---|---|---:|---|---|---|---:|---:|---:|---:|
| claude-code | T1 | compact | 10 | 10/10 [72-100%] | 10/10 [72-100%] | 10/10 [72-100%] | 0.0 | 202 | 12485 | 7 |
| claude-code | T1 | current | 10 | 9/10 [60-98%] | 9/10 [60-98%] | 10/10 [72-100%] | 0.1 | 223 | 13334 | 7 |
| claude-code | T5 | compact | 10 | 10/10 [72-100%] | 10/10 [72-100%] | 10/10 [72-100%] | 0.0 | 357 | 13782 | 20 |
| claude-code | T5 | current | 10 | 9/10 [60-98%] | 9/10 [60-98%] | 10/10 [72-100%] | 0.1 | 354 | 14418 | 17 |
| claude-code | V1 | compact | 10 | 9/10 [60-98%] | 9/10 [60-98%] | 10/10 [72-100%] | 0.1 | 98 | 13333 | 3 |
| claude-code | V1 | current | 10 | 5/10 [24-76%] | 5/10 [24-76%] | 10/10 [72-100%] | 0.5 | 103 | 17619 | 5 |
| claude-code | ALL | compact | 30 | 29/30 [83-99%] | 29/30 [83-99%] | 30/30 [89-100%] | 0.0 | 219 | 13200 | 7 |
| claude-code | ALL | current | 30 | 23/30 [59-88%] | 23/30 [59-88%] | 30/30 [89-100%] | 0.2 | 226 | 15123 | 7 |

Compact minus current, first-try pass rate:

| LLM | Task | Compact | Current | Difference [95% CI] | Fisher p | Code size drop | Verdict |
|---|---|---|---|---|---:|---:|---|
| claude-code | ALL | 29/30 | 23/30 | +20 pp [+2, +38] | 0.05 | 3% | reject: token drop below threshold |
| claude-code | T1 | 10/10 | 9/10 | +10 pp [-19, +40] | 1.00 | 9% | reject: token drop below threshold |
| claude-code | T5 | 10/10 | 9/10 | +10 pp [-19, +40] | 1.00 | -1% | reject: token drop below threshold |
| claude-code | V1 | 9/10 | 5/10 | +40 pp [-0, +68] | 0.14 | 5% | reject: token drop below threshold |
