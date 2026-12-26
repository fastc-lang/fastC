### Fixed
- Avoid MSVC C4127 when comparing integer `bit_cast` results from literals. The tail-call test now probes `musttail` support on clang-cl too.
