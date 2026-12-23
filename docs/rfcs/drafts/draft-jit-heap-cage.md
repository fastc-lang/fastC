# RFC: Proving that emitted JIT code stays in the heap cage

- Discussion: [#318](https://github.com/fastc-lang/fastC/issues/318)
- Status: draft (2.1)

## Summary and motivation

A generator can fill a buffer within bounds and still emit a load through
an unchecked address. V3 on the generator says nothing about that load.
Give the generator a typed builder, then independently validate the final
bytes before granting execute permission. The 2.1 target is a research
prototype with one bounded instruction vocabulary. Keep the proof status
visible separately from the generator's verification level.

## Reservations for 2.0

- #318 — Reserve the prelude capability type `CapExecMemory` once with #326/#307 item 9 and the `Caps.exec_memory` field minted by `caps::init()` in main. Fix the bundle shape before freezing public fields and C layout.
- #318 — No new keywords or annotations. No global type reservations for `CagedAddr`, `Builder`, `CheckedCode` or `Executable`. These are explicitly imported library types. No dependency on `@stack_map`.
- #318 — Freeze the safe execution boundary with the capability. Safe publication requires a checked, immutable owner. Do not promise a safe unchecked byte-to-function conversion or a writable executable view in 2.0. Withdrawing either later would break clients.

## Design

Use the [#338 cage](draft-runtime-permissions.md). Its N zeroed bytes
are one live, pinned, non-executable mapping, disjoint from code, host
stack, handle tables and metadata. N is a power of two up to 2^32. The
trusted loader checks the entire interval [B,B+N) is addressable without
wrap. Treat the contents and all incoming guest values as adversarial.

**Claim.** Starting at an approved entry under the gateway ABI, every
architectural guest data read and write lies wholly within that interval.
Execution stays at decoded instruction boundaries in checked code until a
designated exit to the gateway. Every indirect jump or call must target a
declared, validated entry. The first profile rejects all guest-selected
indirect transfers, including ordinary returns. Only the fixed gateway
exit described below may branch indirectly. Instruction fetch and the trusted gateway's
own accesses are outside the data claim. A fault stops guest execution.

Wrong JS results, arbitrary in-cage corruption, nontermination, denial of
service, timing and speculative execution are outside the theorem. No
guest access to host handles or system services. A later helper ABI needs
its own proof. An engine can interpret unsupported operations.

### Builder and publication

Proposed fragments use explicitly imported `jit` and `exec` modules.

```text
fn copy_word(b: mref(Builder), src: Reg32, dst: Reg32) -> void {
    let a: CagedAddr = jit::mask32(src);
    let v: Word = jit::load32(a);
    let d: CagedAddr = jit::mask32(dst);
    jit::store32(b, d, v);
}

fn publish(cap: ref(CapExecMemory), b: Builder) -> res(Executable, JitError) {
    if let ok(code) = jit::check(b) {
        return exec::seal(cap, code);
    } else err(e) {
        return err(e);
    }
}
```

`jit::new(profile, size)` builds an owned, non-executable instruction list.
Registers are members of a finite guest set. `CagedAddr` is an opaque
expression recipe for a word offset. Only `mask32` constructs one. A load
builds a value expression, store appends a statement, and materialisation
expands each address recipe immediately beside its access. It never caches
a fact about a physical register across intervening instructions. Size and
profile are checked at finalisation. Branches name labels in the builder.
Reject unresolved labels, duplicates and out-of-range displacements.

Seal the constructors in the compiler as for capability fabrication.
No struct literals, field access, casts, arbitrary bytes, host pointers or
user-defined encodings in the safe API. Use finite, nonrecursive recipes
in the first profile. Other backends can test the independent validator
on arbitrary byte slices, receiving diagnostics only.

`jit::check` consumes the builder, lays out instructions, resolves every
relocation, copies into a private allocation and validates that snapshot.
Success returns an opaque move-only `CheckedCode` owning the exact bytes,
profile, N, entry set and exit convention. A boolean or a digest cannot
authorise publication. No borrowed input or mutable alias survives.

`exec::seal` consumes that owner and requires the capability. If placement
or relocation changes bytes, revalidate the final mapping before execution.
Perform all writes while the mapping is private, writable and non-executable.
Freeze writers, validate in place, switch to read/execute, synchronise the
instruction cache as the platform requires, then publish. Never retain a
writable alias. Any error destroys the unpublished mapping. Recompilation
uses a new owner and a fresh check. No patching of live pages.

`exec::run(code, heap, entry)` takes a `ref(Executable)`, an
`mref(Cage)` and an entry ID. The executable is delegated authority like
an open socket. Check entry membership, profile and actual heap size before
entering. The gateway installs B and the exit address, initialises guest
registers, saves host state and restores it on exit. Expose only a word
result or a typed error. Keep the gateway address fixed throughout a run.

### First profile and independent checker

Start with little-endian AArch64, fixed four-byte instructions and a
single entry at offset zero. Require N >= 4 and B aligned to four bytes.
Allow only canonical encodings for selected register arithmetic, direct
branches, conditional branches, word load/store bundles and one exit
bundle. Define a closed table of masks, operand restrictions and semantics
for the versioned profile. Reject every other bit pattern, aliases using
the stack pointer, implicit updates, system operations, embedded data,
literal loads and unmodelled register effects.

For concreteness, use a protected base register and a dedicated scratch.
A memory bundle computes the 32-bit unsigned offset AND (N - 4), then
uses that zero-extended scratch as the only displacement from B in a
four-byte load or store. Use a zero-producing instruction when N = 4.
Since N is a power of two, N - 4 clears the low two bits and all bits
above the cage. Thus 0 <= i <= N - 4 and i is aligned. This builder
**rounds down** by design. To implement a language operation requiring a
misalignment error the generator must test first, as #338 does. A future
bounds-check bundle must guard the full width on every incoming path.

1. Decode the entire immutable byte range, rejecting empty, partial,
   oversized and unknown encodings even in unreachable blocks. Partition
   it into nonoverlapping bundles. Record legal starts in a bitmap.
2. Verify registers and effects independently of the encoder. No guest
   writes to B, the gateway link register, the stack pointer or any
   reserved host state. Scratch only occurs in a complete bundle.
   Permit exactly one exit form, a fixed branch via the protected link
   to the gateway continuation installed on entry. Treat that continuation
   as the sole trusted external entry. No guest-selected indirect target.
3. Check every direct target with widened signed PC arithmetic and every
   fallthrough against the bitmap. Reject the end of the buffer, padding,
   interior instructions and entry metadata pointing inside bundles.
   Every final path must branch, exit or loop. No reliance on reachability
   supplied by the builder.

For a later indirect profile, require a checked entry index into immutable
metadata with a proof that every selected target is a validated entry of
the right ABI. Until then even a builder-generated indirect call fails.
No general host stack, spills, guest calls or exception resumption in 2.1.

## Verification and soundness

Three distinct results belong in the report.

| Result | Evidence required |
|---|---|
| Generator and checker safety | Ordinary fastC obligations for their own reads, arithmetic, loops and ownership |
| Image accepted | Runtime checker succeeded on this immutable image under this profile |
| Confinement theorem | Machine-checked implication from checker acceptance to the property above, with named model and implementation assumptions |

Use VIR bitvectors for instruction words, registers and PC offsets, an SMT
byte array for the image and a bitmap for legal starts. Check length before
subtracting four. Prove decoding cannot read past the image, each pass
advances or exits, and the bitmap matches bundle starts. Extend VIR with
the required array contents and loop invariants before claiming those
proofs. Test each admitted instruction schema against a separate ISA
semantics. Ask SMT for any operands yielding a different decode after
encoding, a reserved-register write, a wrapping address, an out-of-cage
last byte or an illegal successor. Widen address sums to 65 bits. Include
all immediate encodings and relocation limits. An unknown answer leaves
that schema uncertified.

For the general proof, use [RFC 0013](../0013-verified-compiler.md)'s
HOL4 track. Establish decoder agreement with the ISA for **all accepted
bytes**, then preservation of the gateway invariant per bundle, including
intermediate accesses. Induct on executed bundles for every finite prefix.
The base case is the validated entry state. The step preserves protected
registers and reaches another legal start or the fixed exit.
Separately prove encoder faithfulness by decoding each emitted sequence and
relating its effects to the builder expression, including branch layout.
A faulty encoder can yield a different safe program. The confinement
argument relies on the independent decoder even then.

A theorem about a model still needs a refinement proof connecting the
running checker to that model. Until then list the implementation as
trusted and report the gap. Neither V3 nor passing differential tests
licenses a machine-code proof claim. The OS, loader, ISA model, hardware,
gateway and any unverified compiler steps remain assumptions under
[THREAT_MODEL.md](../../../THREAT_MODEL.md).

Validation and W^X are mandatory runtime operations returning errors at
every level. Ordinary V1/V2 safety checks remain when required. Require
strict V3 for the production checker, with no unknown or runtime opt-outs.
Keep an experimental checker visibly separate and validation-only until
the profile's proof gate passes. Never run a solver per generated page or
execute user code at build time.

### Ownership, escape and no-alias

Follow RFCs [0007](../0007-escape-analysis.md), [0008](../0008-heap-ownership.md)
and [0016](../0016-no-alias-mref.md). Moving the builder or checked owner
invalidates all earlier uses. No page pointer or entry function escapes,
including through generic containers or C exports. A run pins both owners
until exit. Reject concurrent teardown, re-entry and competing heap loans.
VIR havocs every cage byte on return. No ghost token may retain a fact about
those bytes. Raw FFI, debugger writes and other unsafe mappings violate
the assumptions and must be visible in review.

### C11 lowering

Use byte buffers, unsigned shifts and explicit little-endian assembly in
portable C11 for gcc, clang and MSVC. No unaligned instruction casts, C
bitfields or casting a data pointer to a C function pointer. Put mapping,
cache synchronisation and the assembly gateway in a small trusted target
adapter. POSIX and Windows adapters must each enforce the publication
protocol, including failure cleanup. A missing adapter, ISA mismatch or
OS denial returns an unsupported/error result. All hosts can validate
fixtures without executing them. Ordinary fastC builds need no JIT runtime.

## Agent feedback, compatibility and cost

Add optional JSON records with profile/version, stage, proof status,
builder span, byte offset, decoded operation and violated invariant.
`JIT003 branch at +40 targets +12 inside bundle +8` suggests branching to
the builder label. `JIT006 stale image` requires rebuilding and rechecking.
Keep fastC PO IDs separate from runtime rejection codes. Show capability
flow and gateway assumptions in review. Never suggest an unsafe cast.

At 2.0 migrate collisions with the reserved capability and regenerate
bundle bindings. In 2.1 use opt-in imports and fresh opaque library types
only. Existing code generation, CLI defaults, V3 meaning and JSON fields
stay unchanged per [VERSIONING.md](../../../VERSIONING.md). Two linear
passes, a bitmap and a private image copy cost time and space proportional
to emitted bytes. Measure publication latency separately from execution.

## Alternatives and fit with direction

A typed builder gives early feedback but trusts encoding and relocation.
The [Native Client validator](https://research.google/pubs/native-client-a-sandbox-for-portable-untrusted-x86-native-code/)
motivates checking the artifact independently. Combining them keeps the
proof target small and the API usable by agents. W^X alone leaves invalid
loads intact. An interpreter is the fallback on unsupported hosts. Full JS
equivalence and a general machine-code proof language exceed this scope.

## Staging and acceptance tests

1. Implement builder and model only. Reject fabricated addresses, duplicate
   labels, use after move and missing capability. Round-trip all schemas
   and compare expression effects to a reference interpreter.
2. Build validation-only fixtures on gcc/clang O0/O2 and MSVC Od/O2.
   Accept N = 4 and 2^32 boundary cases in the model. Reject truncated
   words, wrong masks, base writes, middle targets, fallthrough past end,
   indirect calls and invalid unreachable bytes. Inject decoder faults.
3. Prove the checker obligations and bundle theorem. Require independent
   replay, documented remaining trust and a negative test where an unknown
   solver result prevents certification. Bind evidence to profile and
   checker revisions. A changed decoder invalidates the gate.
4. Enable the first proven profile on a matching host. Test stale mappings,
   alias attempts, failed permission changes, invalid entry IDs, heap size
   mismatch and teardown during a run. Verify no failure path publishes a
   page. Compare accepted programs against the model with guard pages.
   Keep unsupported hosts validation-only.

## Unresolved question

Which target adapter can demonstrate the publication and gateway assumptions
first? Keep execution gated if that evidence slips past 2.1.
