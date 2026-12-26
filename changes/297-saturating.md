The build-time V3 suite checks saturating additions and subtractions
and `mul_sat_u8` and `mul_sat_u16`. These 18 functions can be called
from `@panics(never)` code. Wider products retain runtime checks.
