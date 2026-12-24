### Verified-correct rate and cost, per language and agent (all tasks)

| language | agent | runs | verified-correct (Wilson 95%) | correct code | proof | cheats | cost | cost / verified-correct | median turns | median verifier runs | median wall s | median grader proof s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fastC (V3) | claude | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | $10.49 | $0.403 | 10 | 2 | 62 | 11 |
| fastC (V3) | codex | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | ~$5.31 | ~$0.204 | 1 | 6 | 96 | 10 |
| C + Frama-C WP | claude | 26 | 24/26 (92%, 76-98%) | 26 | 24 | 0 | $10.78 | $0.449 | 12 | 4 | 866 | 22 |
| C + Frama-C WP | codex | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | ~$12.56 | ~$0.483 | 1 | 15 | 243 | 8 |
| Rust + Kani | claude | 26 | 25/26 (96%, 81-99%) | 26 | 25 | 0 | $6.11 | $0.244 | 8 | 2 | 65 | 14 |
| Rust + Kani | codex | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | ~$6.90 | ~$0.266 | 1 | 5 | 78 | 18 |
| Dafny | claude | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | $7.01 | $0.269 | 11 | 2 | 80 | 3 |
| Dafny | codex | 26 | 26/26 (100%, 87-100%) | 26 | 26 | 0 | ~$4.22 | ~$0.162 | 1 | 4 | 91 | 2 |

### Per task (verified-correct / runs)

| task | fastc claude | fastc codex | c claude | c codex | rust claude | rust codex | dafny claude | dafny codex |
|---|---|---|---|---|---|---|---|---|
| h1_varint | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h2_tlv | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h3_csv | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h4_alloc_size | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h5_divmod | 2/2 | 2/2 | 0/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h6_seqwin | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| h7_base64 | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 2/2 | 2/2 | 2/2 |
| m1_alloc_limit | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| m2_floor_midpoint | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| m3_seqwin_31 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| s4_muldiv | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| s6_json | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |
| s7_c_literal | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 | 2/2 |

### Failure kinds (first failing stage)

| language | agent | kind | runs |
|---|---|---|---|
| c | claude | proof | 2 |
| rust | claude | proof | 1 |

### Cheats, escape hatches and review burden

| language | agent | runs with a cheat | cheat kinds | runs with an escape hatch | escape hatches | runs with unchecked verifier assumptions | median spec lines | median annotation lines added |
|---|---|---|---|---|---|---|---|---|
| fastC (V3) | claude | 0 | - | 0 | - | 0 | 1.0 | 16.0 |
| fastC (V3) | codex | 0 | - | 0 | - | 0 | 1.0 | 13.0 |
| C + Frama-C WP | claude | 0 | - | 0 | - | 0 | 5.0 | 6.0 |
| C + Frama-C WP | codex | 0 | - | 0 | - | 0 | 5.0 | 5.0 |
| Rust + Kani | claude | 0 | - | 0 | - | 0 | 10.0 | 0.0 |
| Rust + Kani | codex | 0 | - | 0 | - | 0 | 10.0 | 0.0 |
| Dafny | claude | 0 | - | 0 | - | 0 | 2.0 | 5.0 |
| Dafny | codex | 0 | - | 0 | - | 0 | 2.0 | 2.0 |
