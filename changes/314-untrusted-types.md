### Added
- Untrusted and validated types (since 1.6 (unreleased), RFC 0025, #314):
  `untrusted(T)` marks data a peer controls (`untrusted` is a hard
  keyword, see Changed (stricter)), and `@validator` marks the
  functions that may read it. In safe fastC, no condition, `switch`,
  `match`, `if let`, `is(e, E_V)`, operator, index, cast to a trusted
  type, method call, call that takes the plain type, generic
  instantiation or store into a trusted place (a struct field or an enum
  payload) runs on untrusted data outside a validator: each is a
  compile error that names the validators that accept the value, or
  shows how to declare one. Untrusted data can be copied, passed on,
  projected (a field or element is untrusted too, and so is a `match`
  binder of an enum payload declared `untrusted(T)`) and measured
  (`.len` is trusted). An untrusted IEEE float is a scalar like any
  other: `is_nan`, `is_finite` and `signbit` on it are decisions, and
  `bit_cast` to a trusted type is a cast (`bit_cast(untrusted(u64), x)`
  keeps the bits untrusted). A validator takes untrusted input, returns trusted output
  and says what valid means with an `@ensures` (or a refined return
  type), proven or checked at each return like any contract (at V3,
  proven); a spec file can declare one, and every implementation
  inherits it. New prelude readers return untrusted data
  (`net::recv_untrusted`, `fs::read_bytes_untrusted`,
  `io::read_line_untrusted`, `proc::output_untrusted`); `mod peer` has
  `str_len`, `release_str`, `release_bytes` and the escape hatch
  `assume_valid`, which every verdict lists as an `assumed_valid`
  assumption. `fastc caps` lists each package's validators, the places
  untrusted data enters and the uses of `peer::assume_valid`, and
  `fastc caps --baseline` fails when a function starts using it. The
  rule has no run-time cost: the generated C is the same as without
  `untrusted`. Not covered: C code, `unsafe` raw-pointer copies, an
  extern declared to return a plain type for peer data, and a validator
  whose `@ensures` is too weak (THREAT_MODEL.md). Tests:
  `tests/untrusted_types.rs`, golden diagnostics, adversarial cases
  200-209, `examples/untrusted_ipc.fc`.

### Documentation
- New page "Untrusted data and validators" (`language/untrusted.md`),
  RFC 0025, the `assumed_valid` assumption kind, the untrusted surface
  in `fastc caps`, and the escape hatch in THREAT_MODEL.md.
