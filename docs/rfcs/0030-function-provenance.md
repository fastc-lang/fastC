# RFC 0030: Function provenance

- Discussion [#264](https://github.com/fastc-lang/fastC/issues/264)
- Status draft

## Motivation and design

Two implementations of one spec can come from different agents. A package revision alone cannot identify which one changed. Emit a sorted, hash-chained function inventory on project builds. Join the compiler's source definitions with a factory-supplied work order, RFC 0002 spec bindings, RFC 0009 lock entries and the optional proof manifest digest. The [CLI and schema](../../documentation/docs/cli/why.md) define the inputs, null cases, chain encoding, SBOM reference and lookup errors.

## Verification and fit with DIRECTION.md

The work order is data. It cannot change proof decisions or remove checks. Independent consumers can pin the chain head in a signed SBOM and replay the bundle. Missing evidence stays visible. Git history inference would require a checkout and can misattribute squash merges.

## Compatibility and cost

Additive for the next minor. Projects opting into declarations reserve `fastc-changes.json`. Old project cache entries without definitions miss once. Formatting and hashing definitions costs time proportional to their rendered size. The inventory uses one entry per source function. Review should settle whether a future release needs a built-in strict policy alongside the CI recipe.
