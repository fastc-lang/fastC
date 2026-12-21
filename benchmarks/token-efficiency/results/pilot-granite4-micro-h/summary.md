<!-- Generated 2026-12-20T12:28:49Z -->
<!-- LLMs: granite=granite4:micro-h; trials per cell: 3; max repairs: 2 -->
<!-- code tokens: o200k_base -->

| LLM | Task | Arm | Trials | First-try compile | First-try pass | Pass within repairs | Mean repairs | Code tokens (o200k, first answer) | Tokens per verified fn | Median time to pass (s) |
|---|---|---|---:|---|---|---|---:|---:|---:|---:|
| granite | T1 | compact | 3 | 0/3 [0-56%] | 0/3 [0-56%] | 0/3 [0-56%] | - | 202 | - | - |
| granite | T1 | current | 3 | 2/3 [21-94%] | 0/3 [0-56%] | 0/3 [0-56%] | - | 185 | - | - |
| granite | V1 | compact | 3 | 0/3 [0-56%] | 0/3 [0-56%] | 0/3 [0-56%] | - | 76 | - | - |
| granite | V1 | current | 3 | 1/3 [6-79%] | 0/3 [0-56%] | 0/3 [0-56%] | - | 75 | - | - |
| granite | V2 | compact | 3 | 0/3 [0-56%] | 0/3 [0-56%] | 0/3 [0-56%] | - | 85 | - | - |
| granite | V2 | current | 3 | 1/3 [6-79%] | 1/3 [6-79%] | 1/3 [6-79%] | 0.0 | 64 | 17477 | 51 |
| granite | ALL | compact | 9 | 0/9 [0-30%] | 0/9 [0-30%] | 0/9 [0-30%] | - | 121 | - | - |
| granite | ALL | current | 9 | 4/9 [19-73%] | 1/9 [2-44%] | 1/9 [2-44%] | 0.0 | 108 | 66992 | 51 |

Compact minus current, first-try pass rate:

| LLM | Task | Compact | Current | Difference [95% CI] | Fisher p | Code size drop | Verdict |
|---|---|---|---|---|---:|---:|---|
| granite | ALL | 0/9 | 1/9 | -11 pp [-44, +20] | 1.00 | -12% | insufficient N |
| granite | T1 | 0/3 | 0/3 | +0 pp [-56, +56] | 1.00 | -9% | insufficient N |
| granite | V1 | 0/3 | 0/3 | +0 pp [-56, +56] | 1.00 | -2% | insufficient N |
| granite | V2 | 0/3 | 1/3 | -33 pp [-79, +29] | 1.00 | -34% | insufficient N |

