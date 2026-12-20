| task | claude | codex | opencode |
|---|---|---|---|
| t1_agent_bug | PASS | PASS | auth_error / auth_error |
| t2_midpoint | PASS | PASS | auth_error / auth_error |
| t3_port_ring | PASS | PASS | auth_error / auth_error |
| t4_cap_read | PASS | PASS | auth_error / auth_error |
| t5_disproved_call | PASS | PASS | auth_error / auth_error |
| t6_spec_gap | PASS | PASS | auth_error / auth_error |

| agent | task | try | status | pass | failed stages | wall s | turns | tool calls | denied | fastc MCP tools | skill | in tok | out tok | cost USD |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| claude | t1_agent_bug | 1 | ok | True | - | 15.9 | 4 | 3 | 0 | - | False | 72442 | 889 | 0.1327 |
| claude | t2_midpoint | 1 | ok | True | - | 12.1 | 4 | 3 | 0 | - | False | 71197 | 638 | 0.1233 |
| claude | t3_port_ring | 1 | ok | True | - | 14.3 | 5 | 4 | 0 | - | False | 97406 | 1226 | 0.1483 |
| claude | t4_cap_read | 1 | ok | True | - | 31.8 | 15 | 13 | 1 | caps_summary, check, prove | True | 315114 | 3307 | 0.3129 |
| claude | t5_disproved_call | 1 | ok | True | - | 17.1 | 8 | 7 | 1 | - | False | 149528 | 1568 | 0.17 |
| claude | t6_spec_gap | 1 | ok | True | - | 21.7 | 4 | 3 | 1 | - | False | 99833 | 2047 | 0.1756 |
| codex | t1_agent_bug | 1 | ok | True | - | 44.9 | 1 | 10 |  | - | True | 112409 | 627 |  |
| codex | t2_midpoint | 1 | ok | True | - | 19.0 | 1 | 4 |  | - | True | 50578 | 255 |  |
| codex | t3_port_ring | 1 | ok | True | - | 32.9 | 1 | 8 |  | - | True | 87508 | 783 |  |
| codex | t4_cap_read | 1 | ok | True | - | 56.1 | 1 | 18 |  | - | True | 198238 | 1179 |  |
| codex | t5_disproved_call | 1 | ok | True | - | 36.0 | 1 | 7 |  | - | True | 73390 | 492 |  |
| codex | t6_spec_gap | 1 | ok | True | - | 30.0 | 1 | 6 |  | - | True | 70398 | 640 |  |
| opencode | t1_agent_bug | 1 | auth_error | False | v3,tests | 12.6 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t1_agent_bug | 2 | auth_error | False | v3,tests | 12.0 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t2_midpoint | 1 | auth_error | False | v3,tests | 6.5 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t2_midpoint | 2 | auth_error | False | v3,tests | 5.8 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t3_port_ring | 1 | auth_error | False | tests,spec | 4.6 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t3_port_ring | 2 | auth_error | False | tests,spec | 4.9 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t4_cap_read | 1 | auth_error | False | tests,spec | 5.9 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t4_cap_read | 2 | auth_error | False | tests,spec | 5.2 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t5_disproved_call | 1 | auth_error | False | v3,tests | 4.9 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t5_disproved_call | 2 | auth_error | False | v3,tests | 5.0 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t6_spec_gap | 1 | auth_error | False | report | 4.5 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
| opencode | t6_spec_gap | 2 | auth_error | False | report | 5.0 | 1 | 0 |  | - | False | 0 | 0 | 0.0 |
