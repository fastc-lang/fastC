### Fixed
- Evaluate the operand of a narrowing signed cast before applying assumptions about its result. The VIR evaluator now reports arithmetic traps in that operand consistently with generated C (#647).
