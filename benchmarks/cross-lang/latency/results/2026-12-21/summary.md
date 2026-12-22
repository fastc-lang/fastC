| fixture | lang | tool | edit | runs | failed | median ms | min ms | max ms |
|---|---|---|---|---|---|---|---|---|
| track-a | fastc | fastc check | const | 10 | 0 | 646 | 353 | 1,203 |
| track-a | fastc | fastc check | body | 10 | 0 | 596 | 436 | 1,031 |
| track-a | fastc | fastc check | fn | 10 | 0 | 439 | 345 | 770 |
| track-a | fastc | fastc build V1 (unproved) --cc | const | 10 | 0 | 929 | 611 | 1,191 |
| track-a | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 727 | 620 | 1,064 |
| track-a | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 760 | 608 | 1,691 |
| track-a | fastc | fastc prove | const | 10 | 0 | 374 | 314 | 541 |
| track-a | fastc | fastc prove | body | 10 | 0 | 375 | 293 | 514 |
| track-a | fastc | fastc prove | fn | 10 | 0 | 334 | 274 | 394 |
| track-a | fastc | fastc build V3 --cc | const | 10 | 0 | 575 | 335 | 1,017 |
| track-a | fastc | fastc build V3 --cc | body | 10 | 0 | 401 | 314 | 544 |
| track-a | fastc | fastc build V3 --cc | fn | 10 | 0 | 323 | 299 | 519 |
| track-a | fastc | fastc build V3 --cc, cold cache | const | 10 | 0 | 743 | 653 | 937 |
| track-a | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 667 | 622 | 892 |
| track-a | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 736 | 700 | 800 |
| track-a | rust | cargo check | const | 10 | 0 | 84 | 78 | 97 |
| track-a | rust | cargo check | body | 10 | 0 | 83 | 77 | 92 |
| track-a | rust | cargo check | fn | 10 | 0 | 67 | 61 | 74 |
| track-a | rust | cargo build | const | 10 | 0 | 159 | 144 | 200 |
| track-a | rust | cargo build | body | 10 | 0 | 159 | 149 | 165 |
| track-a | rust | cargo build | fn | 10 | 0 | 136 | 124 | 152 |
| track-a | rust | rustc -C incremental | const | 10 | 0 | 122 | 111 | 142 |
| track-a | rust | rustc -C incremental | body | 10 | 0 | 126 | 114 | 146 |
| track-a | rust | rustc -C incremental | fn | 10 | 0 | 101 | 96 | 113 |
| a1_parse_u32 | fastc | fastc check | body | 10 | 0 | 157 | 148 | 166 |
| a1_parse_u32 | fastc | fastc check | fn | 10 | 0 | 165 | 152 | 190 |
| a1_parse_u32 | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 173 | 159 | 190 |
| a1_parse_u32 | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 166 | 159 | 178 |
| a1_parse_u32 | fastc | fastc prove | body | 10 | 0 | 115 | 101 | 129 |
| a1_parse_u32 | fastc | fastc prove | fn | 10 | 0 | 122 | 104 | 138 |
| a1_parse_u32 | fastc | fastc build V3 --cc | body | 10 | 0 | 165 | 154 | 187 |
| a1_parse_u32 | fastc | fastc build V3 --cc | fn | 10 | 0 | 169 | 155 | 189 |
| a1_parse_u32 | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 300 | 281 | 360 |
| a1_parse_u32 | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 294 | 258 | 528 |
| a1_parse_u32 | rust | cargo check | body | 10 | 0 | 48 | 39 | 52 |
| a1_parse_u32 | rust | cargo check | fn | 10 | 0 | 38 | 37 | 43 |
| a1_parse_u32 | rust | cargo build | body | 10 | 0 | 48 | 43 | 53 |
| a1_parse_u32 | rust | cargo build | fn | 10 | 0 | 43 | 39 | 55 |
| a1_parse_u32 | rust | cargo test (build + run) | body | 10 | 0 | 149 | 135 | 159 |
| a1_parse_u32 | rust | cargo test (build + run) | fn | 10 | 0 | 139 | 127 | 164 |
| a1_parse_u32 | rust | cargo kani | body | 5 | 0 | 2,121 | 2,042 | 2,339 |
| a1_parse_u32 | rust | cargo kani | fn | 5 | 0 | 2,185 | 1,989 | 2,466 |
| a2_rle_encode | fastc | fastc check | body | 10 | 0 | 150 | 143 | 160 |
| a2_rle_encode | fastc | fastc check | fn | 10 | 0 | 154 | 143 | 166 |
| a2_rle_encode | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 167 | 158 | 186 |
| a2_rle_encode | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 174 | 158 | 192 |
| a2_rle_encode | fastc | fastc prove | body | 10 | 0 | 110 | 100 | 120 |
| a2_rle_encode | fastc | fastc prove | fn | 10 | 0 | 100 | 95 | 115 |
| a2_rle_encode | fastc | fastc build V3 --cc | body | 10 | 0 | 160 | 152 | 373 |
| a2_rle_encode | fastc | fastc build V3 --cc | fn | 10 | 0 | 158 | 152 | 170 |
| a2_rle_encode | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 542 | 516 | 574 |
| a2_rle_encode | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 527 | 498 | 592 |
| a2_rle_encode | rust | cargo check | body | 10 | 0 | 42 | 37 | 46 |
| a2_rle_encode | rust | cargo check | fn | 10 | 0 | 38 | 35 | 42 |
| a2_rle_encode | rust | cargo build | body | 10 | 0 | 41 | 37 | 51 |
| a2_rle_encode | rust | cargo build | fn | 10 | 0 | 41 | 38 | 47 |
| a2_rle_encode | rust | cargo test (build + run) | body | 10 | 0 | 135 | 128 | 150 |
| a2_rle_encode | rust | cargo test (build + run) | fn | 10 | 0 | 135 | 124 | 377 |
| a3_find_sorted | fastc | fastc check | body | 10 | 0 | 134 | 128 | 138 |
| a3_find_sorted | fastc | fastc check | fn | 10 | 0 | 129 | 124 | 139 |
| a3_find_sorted | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 145 | 138 | 152 |
| a3_find_sorted | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 162 | 143 | 284 |
| a3_find_sorted | fastc | fastc prove | body | 10 | 0 | 100 | 94 | 108 |
| a3_find_sorted | fastc | fastc prove | fn | 10 | 0 | 96 | 87 | 116 |
| a3_find_sorted | fastc | fastc build V3 --cc | body | 10 | 0 | 156 | 139 | 278 |
| a3_find_sorted | fastc | fastc build V3 --cc | fn | 10 | 0 | 148 | 143 | 168 |
| a3_find_sorted | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 145 | 137 | 168 |
| a3_find_sorted | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 148 | 136 | 156 |
| a3_find_sorted | rust | cargo check | body | 10 | 0 | 43 | 39 | 46 |
| a3_find_sorted | rust | cargo check | fn | 10 | 0 | 39 | 37 | 44 |
| a3_find_sorted | rust | cargo build | body | 10 | 0 | 43 | 42 | 52 |
| a3_find_sorted | rust | cargo build | fn | 10 | 0 | 38 | 35 | 45 |
| a3_find_sorted | rust | cargo test (build + run) | body | 10 | 0 | 177 | 165 | 388 |
| a3_find_sorted | rust | cargo test (build + run) | fn | 10 | 0 | 174 | 169 | 183 |
| a3_find_sorted | rust | cargo kani | body | 5 | 0 | 3,530 | 3,215 | 3,972 |
| a3_find_sorted | rust | cargo kani | fn | 5 | 0 | 3,408 | 3,106 | 3,786 |
| a4_ring_buffer | fastc | fastc check | body | 10 | 0 | 134 | 122 | 139 |
| a4_ring_buffer | fastc | fastc check | fn | 10 | 0 | 145 | 136 | 150 |
| a4_ring_buffer | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 160 | 147 | 304 |
| a4_ring_buffer | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 160 | 147 | 170 |
| a4_ring_buffer | fastc | fastc prove | body | 10 | 0 | 102 | 89 | 115 |
| a4_ring_buffer | fastc | fastc prove | fn | 10 | 0 | 94 | 88 | 112 |
| a4_ring_buffer | fastc | fastc build V3 --cc | body | 10 | 0 | 146 | 137 | 155 |
| a4_ring_buffer | fastc | fastc build V3 --cc | fn | 10 | 0 | 149 | 137 | 233 |
| a4_ring_buffer | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 162 | 149 | 167 |
| a4_ring_buffer | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 154 | 146 | 178 |
| a4_ring_buffer | rust | cargo check | body | 10 | 0 | 45 | 40 | 49 |
| a4_ring_buffer | rust | cargo check | fn | 10 | 0 | 46 | 38 | 218 |
| a4_ring_buffer | rust | cargo build | body | 10 | 0 | 49 | 46 | 54 |
| a4_ring_buffer | rust | cargo build | fn | 10 | 0 | 47 | 42 | 55 |
| a4_ring_buffer | rust | cargo test (build + run) | body | 10 | 0 | 131 | 121 | 175 |
| a4_ring_buffer | rust | cargo test (build + run) | fn | 10 | 0 | 131 | 124 | 152 |
| a5_utf8_valid | fastc | fastc check | body | 10 | 0 | 143 | 129 | 148 |
| a5_utf8_valid | fastc | fastc check | fn | 10 | 0 | 146 | 133 | 159 |
| a5_utf8_valid | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 168 | 158 | 184 |
| a5_utf8_valid | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 170 | 158 | 178 |
| a5_utf8_valid | fastc | fastc prove | body | 10 | 0 | 106 | 97 | 115 |
| a5_utf8_valid | fastc | fastc prove | fn | 10 | 0 | 111 | 109 | 132 |
| a5_utf8_valid | fastc | fastc build V3 --cc | body | 10 | 0 | 170 | 157 | 353 |
| a5_utf8_valid | fastc | fastc build V3 --cc | fn | 10 | 0 | 172 | 157 | 178 |
| a5_utf8_valid | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 1,322 | 1,288 | 1,536 |
| a5_utf8_valid | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 1,300 | 1,254 | 1,470 |
| a5_utf8_valid | rust | cargo check | body | 10 | 0 | 53 | 48 | 229 |
| a5_utf8_valid | rust | cargo check | fn | 10 | 0 | 44 | 39 | 53 |
| a5_utf8_valid | rust | cargo build | body | 10 | 0 | 49 | 46 | 53 |
| a5_utf8_valid | rust | cargo build | fn | 10 | 0 | 43 | 38 | 46 |
| a5_utf8_valid | rust | cargo test (build + run) | body | 10 | 0 | 160 | 148 | 246 |
| a5_utf8_valid | rust | cargo test (build + run) | fn | 10 | 0 | 158 | 144 | 181 |
| a5_utf8_valid | rust | cargo kani | body | 5 | 0 | 13,961 | 13,092 | 40,406 |
| a5_utf8_valid | rust | cargo kani | fn | 5 | 0 | 20,951 | 13,007 | 33,946 |
| a6_copy_file | fastc | fastc check | body | 10 | 0 | 144 | 123 | 247 |
| a6_copy_file | fastc | fastc check | fn | 10 | 0 | 221 | 152 | 406 |
| a6_copy_file | fastc | fastc build V1 (unproved) --cc | body | 10 | 0 | 291 | 178 | 509 |
| a6_copy_file | fastc | fastc build V1 (unproved) --cc | fn | 10 | 0 | 184 | 168 | 201 |
| a6_copy_file | fastc | fastc prove | body | 10 | 0 | 176 | 101 | 315 |
| a6_copy_file | fastc | fastc prove | fn | 10 | 0 | 203 | 88 | 394 |
| a6_copy_file | fastc | fastc build V3 --cc | body | 10 | 0 | 232 | 175 | 423 |
| a6_copy_file | fastc | fastc build V3 --cc | fn | 10 | 0 | 292 | 211 | 408 |
| a6_copy_file | fastc | fastc build V3 --cc, cold cache | body | 10 | 0 | 328 | 219 | 739 |
| a6_copy_file | fastc | fastc build V3 --cc, cold cache | fn | 10 | 0 | 291 | 199 | 457 |
| a6_copy_file | rust | cargo check | body | 10 | 0 | 67 | 54 | 351 |
| a6_copy_file | rust | cargo check | fn | 10 | 0 | 122 | 59 | 207 |
| a6_copy_file | rust | cargo build | body | 10 | 0 | 79 | 68 | 246 |
| a6_copy_file | rust | cargo build | fn | 10 | 0 | 58 | 48 | 83 |
| a6_copy_file | rust | cargo test (build + run) | body | 10 | 0 | 185 | 131 | 343 |
| a6_copy_file | rust | cargo test (build + run) | fn | 10 | 0 | 141 | 128 | 887 |
