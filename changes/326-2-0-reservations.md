### Changed (stricter)
- **Breaking (2.0):** the 2.0 freeze reserves what 2.1 features need, so
  they can land in a minor without changing any valid program (#326,
  RFC 0031, accepted).
  - `capture`, `dyn`, `frozen` and `view` are hard keywords with no
    production yet, so none of them can be a name, a module (`view::`,
    `frozen::`) or a field. Each use is the error "`view` is reserved for
    2.1 (views and iteration); rename it — `fastc fix` can".
    `fastc fix FILE` renames every such identifier in the file to
    `view_2` (or the next unused suffix), like `untrusted` in 1.6, and
    leaves comments and strings alone. The rename is per file: a public
    name other files use must be renamed there too.
  - `@private`, `@packed`, `@align`, `@bits`, `@depends`, `@globals`,
    `@declassify`, `@always`, `@eventually`, `@realtime`, `@draft`,
    `@step` and `@steps` are reserved annotations. Each is the error
    "`@packed` is reserved for a later release (engine data types)".
    They were already errors as unknown annotations.
  - A struct, enum, opaque type, alias, trait or type parameter can't be
    named `CapThread`, `CapAlloc`, `CapMemoryPressure`, `CapLocalIpc`,
    `CapHandleTransfer`, `CapSignalWatch`, `CapExecMemory` or `Handle`
    (reserved for the prelude's capabilities and `Handle[T]`). The error
    says to rename it, for example to `Handle_2`.
  - The contextual 2.1 forms (postfix `?`, `?[path]`, `for x in`, `old(e)`,
    `in`, `..=` and `==>` in contracts, `labelled(T, L)`, `secret(T)`,
    `perm(T, p)`, `caged(T)`, `machine Name {`, `session Name {`,
    `ascii "..."` patterns, `spec pred` / `spec const` / `spec type`,
    `use spec ...` and `extern "C" isolated(...)`) stay rejected, and the
    words in them stay ordinary names. The grammar reference lists every
    reservation.
  - Renamed in this repository: the prelude parameters `view` of
    `hashmap::get` and `fc_hm_data` (now `key`) and `capture` of
    `fc_proc_spawn` (now `keep_output`). Parameter names are not part of
    a call, so no caller changes.
