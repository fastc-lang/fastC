### Fixed
- `fastc prove` lists blocking V3 safety checks with locations, solver evidence and repair advice. Loop models identify potentially unreachable states, and invariant failures highlight risky casts.
- `fastc fix --v3` tries parameter bounds for slice and vector reads and checks the proposed clauses with Z3.
- Obligation reports show source names and distinguish entry checks removed by call-site proofs from runtime checks.
