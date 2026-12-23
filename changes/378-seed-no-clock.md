### Fixed
- The HashMap seed fallback no longer calls `clock()`. wasm32-wasi marks it deprecated, so cross builds with zig 0.16 and `-Werror` failed to compile the runtime (#378 follow-up).
