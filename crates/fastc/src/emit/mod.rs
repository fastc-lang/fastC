//! C11 code emitter

mod decl;
mod expr;
mod stmt;

use crate::lower::{CBinOp, CConst, CDecl, CExpr, CFile, CFnDef, CStmt, CType, CUnaryOp};

/// The placeholder member a field-less struct is given in C (C11 has no
/// empty structs). In the runtime's reserved `fc_` namespace, so it can't
/// clash with a fastC field.
const EMPTY_STRUCT_FIELD: &str = "fc_empty";

/// What a header declares ([`Emitter::emit_header`]): the exported
/// functions, the exported constants (but not one pointing to a
/// `bytes("...")` buffer, whose name is only unique in its own file), and
/// the type definitions they need, directly or through fields and
/// payloads.
fn header_view(file: &CFile) -> CFile {
    let mut view = file.clone();
    view.fn_defs.retain(|d| d.exported);
    let buffers: std::collections::HashSet<&str> =
        file.byte_buffers.iter().map(|b| b.name.as_str()).collect();
    view.consts.retain(|c| {
        let mut ids = std::collections::HashSet::new();
        idents_in_expr(&c.value, &mut ids);
        c.exported && !ids.iter().any(|i| buffers.contains(i.as_str()))
    });
    view.byte_buffers.clear();
    let defs: std::collections::HashMap<&str, &CDecl> = file
        .type_defs
        .iter()
        .map(|d| (crate::lower::decl_name(d), d))
        .collect();
    let mut work: Vec<String> = Vec::new();
    for d in &view.fn_defs {
        type_names(&d.return_type, &mut work);
        for p in &d.params {
            type_names(&p.ty, &mut work);
        }
    }
    for c in &view.consts {
        type_names(&c.ty, &mut work);
    }
    let mut keep = std::collections::HashSet::new();
    while let Some(n) = work.pop() {
        if !keep.insert(n.clone()) {
            continue;
        }
        match defs.get(n.as_str()) {
            Some(CDecl::Struct { fields, .. }) => {
                for f in fields {
                    type_names(&f.ty, &mut work);
                }
            }
            Some(CDecl::Typedef { ty, .. }) => type_names(ty, &mut work),
            // An enum with payloads (RFC 0011) needs its tag type and
            // its payloads' types.
            Some(CDecl::TaggedUnion {
                tag_type, members, ..
            }) => {
                work.push(tag_type.clone());
                for t in members.iter().flat_map(|(_, p)| p) {
                    type_names(t, &mut work);
                }
            }
            Some(CDecl::Enum { .. }) | None => {}
        }
    }
    view.type_defs
        .retain(|d| keep.contains(crate::lower::decl_name(d)));
    view
}

/// The names of the type definitions `ty` refers to.
fn type_names(ty: &CType, out: &mut Vec<String>) {
    match ty {
        CType::Named(n) => out.push(n.clone()),
        CType::Ptr(t) | CType::ConstPtr(t) | CType::Array(t, _) => type_names(t, out),
        CType::Slice(t) | CType::Opt(t) => {
            out.extend(crate::lower::generic_struct_name(ty));
            type_names(t, out);
        }
        CType::Res(a, b) => {
            out.extend(crate::lower::generic_struct_name(ty));
            type_names(a, out);
            type_names(b, out);
        }
        CType::FnPtr { params, ret } => {
            for p in params {
                type_names(p, out);
            }
            type_names(ret, out);
        }
        _ => {}
    }
}

/// `FC_PRELUDE_ABI` of the headers this compiler writes: a hash of its
/// version, so including headers of fastC libraries built by different
/// compilers (whose shared types may differ) is a compile error.
fn prelude_abi() -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in crate::VERSION.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("0x{h:08x}u")
}

/// The storage class a function is emitted with: none for one with
/// external linkage, `FC_INTERNAL` (`static`, defined by the runtime
/// header) for every other (#307).
fn linkage(def: &CFnDef) -> &'static str {
    if def.exported { "" } else { "FC_INTERNAL " }
}

mod units;

pub use units::Units;

/// C code emitter
pub struct Emitter {
    output: String,
    indent: usize,
    /// Where each function definition's text is in `output`, in emission
    /// order, when [`Emitter::emit_split`] asked for them, with where its
    /// `FC_INTERNAL ` storage class is, if it has one.
    def_ranges: Option<Vec<(std::ops::Range<usize>, Option<usize>)>>,
    /// Where the last function definition's `FC_INTERNAL ` was written.
    last_internal: Option<usize>,
    /// Declaring functions in the shared header of translation units:
    /// `FC_UNIT_INTERNAL` instead of `FC_INTERNAL` ([`units`]).
    unit_linkage: bool,
    /// The text of each function body emitted, by function name, when
    /// [`Emitter::capture_bodies`] asked for them: what a build records
    /// to replay as [`crate::lower::Verbatim`] (RFC 0015, #231).
    bodies: Option<std::collections::HashMap<String, String>>,
}

impl Emitter {
    pub fn new() -> Self {
        Self {
            output: String::new(),
            indent: 0,
            def_ranges: None,
            last_internal: None,
            unit_linkage: false,
            bodies: None,
        }
    }

    /// Keep the text of every function body the next emission writes
    /// ([`Emitter::take_bodies`]).
    pub fn capture_bodies(&mut self) {
        self.bodies = Some(std::collections::HashMap::new());
    }

    /// The bodies captured since [`Emitter::capture_bodies`], by function
    /// name: the statements between the braces, as written.
    pub fn take_bodies(&mut self) -> std::collections::HashMap<String, String> {
        self.bodies.take().unwrap_or_default()
    }

    /// Emit a C header file with include guards, type definitions,
    /// constants and function prototypes. The header is self-contained:
    /// it pulls in the runtime (which defines the built-in slice types)
    /// and defines every type its declarations use.
    ///
    /// It is the library's interface (#307): the functions with external
    /// linkage ([`CFnDef::exported`]), the constants declared at the root
    /// of the file, and the types those need, nothing else. The prelude's
    /// and the generated types (`Str`, `Vec_u8`, `fc_opt_int32_t`) are
    /// guarded by name, so one C file can include the headers of several
    /// fastC libraries built by the same compiler.
    pub fn emit_header(&mut self, file: &CFile, module_name: &str) -> String {
        self.output.clear();
        let guard = header_guard(module_name);
        let file = &header_view(file);

        // Include guard
        self.line(&format!("#ifndef {}", guard));
        self.line(&format!("#define {}", guard));
        self.blank();

        // The runtime goes first: it sets the feature-test macros the
        // system headers below depend on.
        self.line("#include \"fastc_runtime.h\"");
        self.line("#include <stdint.h>");
        self.line("#include <stddef.h>");
        self.line("#include <stdbool.h>");
        self.blank();

        // The shared types are the same in every library only when one
        // compiler built them all.
        let abi = prelude_abi();
        self.line(&format!(
            "#if defined(FC_PRELUDE_ABI) && FC_PRELUDE_ABI != {abi}"
        ));
        self.line(
            "#error \"fastC libraries built by different fastc versions: rebuild them with one\"",
        );
        self.line("#endif");
        self.line(&format!("#define FC_PRELUDE_ABI {abi}"));
        self.blank();

        self.emit_type_section(file, true);

        // Constants. `static` gives each including translation unit its
        // own copy; unused ones in a header don't warn. The byte buffers
        // a slice constant points to come first.
        let mut in_consts = std::collections::HashSet::new();
        for c in &file.consts {
            idents_in_expr(&c.value, &mut in_consts);
        }
        for b in file
            .byte_buffers
            .iter()
            .filter(|b| in_consts.contains(&b.name))
        {
            self.emit_byte_buffer(b);
        }
        for t in file.tables.iter().filter(|t| in_consts.contains(&t.name)) {
            self.emit_table(t);
        }
        for c in &file.consts {
            self.emit_const(c);
        }
        if !file.consts.is_empty() {
            self.blank();
        }

        // Function prototypes (sorted for determinism)
        let mut fn_defs: Vec<_> = file.fn_defs.iter().collect();
        fn_defs.sort_by_key(|f| &f.name);

        for def in &fn_defs {
            self.emit_checked_entry_doc(def);
            self.emit_fn_forward_decl(def);
        }

        self.blank();
        self.line(&format!("#endif /* {} */", guard));

        self.output.clone()
    }

    /// Emit a C file
    pub fn emit(&mut self, file: &CFile) -> String {
        self.output.clear();

        // Header comment
        self.line("/* Generated by fastc - do not edit */");
        self.blank();

        // Includes (sorted for determinism)
        let mut includes = file.includes.clone();
        includes.sort();
        for inc in &includes {
            self.line(&format!("#include {}", inc));
        }
        self.blank();
        if file.needs_musttail {
            // `become` to another function (RFC 0024) is a guaranteed tail
            // call; a compiler that can't make one must not build this.
            self.line("#ifndef FC_MUSTTAIL");
            self.line(
                "#error \"fastC: `become` to another function needs a C compiler with \
                 __attribute__((musttail)) (Clang 13 or later, GCC 15 or later)\"",
            );
            self.line("#endif");
            self.blank();
        }
        let after_includes = self.output.len();

        // A function nothing calls (a private helper, say) is `static`:
        // MSVC's /W4 reports it (C4505), gcc and clang don't
        // (`FC_INTERNAL` marks it unused).
        self.line("#if defined(_MSC_VER) && !defined(__clang__)");
        self.line("#pragma warning(disable : 4505)");
        self.line("#endif");
        self.blank();

        self.emit_type_section(file, false);

        // Constants used by the code. Only referenced ones are emitted: an
        // unused file-scope `static const` trips `-Wunused-const-variable`
        // (part of `-Wall` for C), and nothing outside this translation
        // unit can see it anyway. Initializers are already folded, so
        // emission order doesn't matter.
        let used = collect_used_idents(file);
        // The buffers of `bytes("...")` literals the code or a used
        // constant points to.
        let mut buffers_used = used.clone();
        for c in file.consts.iter().filter(|c| used.contains(&c.name)) {
            idents_in_expr(&c.value, &mut buffers_used);
        }
        let mut any_const = false;
        for b in file
            .byte_buffers
            .iter()
            .filter(|b| buffers_used.contains(&b.name))
        {
            self.emit_byte_buffer(b);
            any_const = true;
        }
        for t in file
            .tables
            .iter()
            .filter(|t| buffers_used.contains(&t.name))
        {
            self.emit_table(t);
            any_const = true;
        }
        for c in file.consts.iter().filter(|c| used.contains(&c.name)) {
            self.emit_const(c);
            any_const = true;
        }
        if any_const {
            self.blank();
        }

        // Function prototypes
        for proto in &file.fn_protos {
            self.emit_fn_proto(proto);
        }
        if !file.fn_protos.is_empty() {
            self.blank();
        }

        // Generate forward declarations for all functions (sorted by name for determinism)
        let mut fn_defs: Vec<_> = file.fn_defs.iter().collect();
        fn_defs.sort_by_key(|f| &f.name);

        // Emit forward declarations
        for def in &fn_defs {
            self.emit_fn_forward_decl(def);
        }
        if !fn_defs.is_empty() {
            self.blank();
        }

        // Function definitions
        for (i, def) in fn_defs.iter().enumerate() {
            let start = self.output.len();
            self.last_internal = None;
            self.emit_fn_def(def);
            if let Some(ranges) = self.def_ranges.as_mut() {
                ranges.push((start..self.output.len(), self.last_internal.take()));
            }
            if i < fn_defs.len() - 1 {
                self.blank();
            }
        }

        // A program with floats gets the checks of the compiler settings
        // its floats rely on (RFC 0020), after the includes.
        if uses_floats(&self.output[after_includes..]) {
            self.output.insert_str(after_includes, FC_IEEE_CHECKS);
            // The definitions recorded for the units moved with the text
            // after the insertion (a split build of a program with
            // floats cut every unit at the wrong offsets).
            if let Some(ranges) = self.def_ranges.as_mut() {
                let n = FC_IEEE_CHECKS.len();
                for (range, internal) in ranges.iter_mut() {
                    *range = range.start + n..range.end + n;
                    if let Some(at) = internal {
                        *at += n;
                    }
                }
            }
        }
        self.output.clone()
    }

    /// Forward declarations, struct-tag typedefs, function-pointer
    /// typedefs and full type definitions: everything both the `.c` file
    /// and the header need before constants and prototypes.
    ///
    /// With `guarded` (a header), each of [`CFile::shared_types`] is
    /// defined inside `#ifndef FC_TYPE_<name>`.
    fn emit_type_section(&mut self, file: &CFile, guarded: bool) {
        // Forward declarations
        for decl in &file.forward_decls {
            self.emit_decl(decl);
        }

        // Struct-tag forward declarations. Emitted before the full
        // typedefs so a struct field of type `Other*` works even when
        // the topological sort can't pull `Other`'s full definition
        // ahead (pointers don't require complete types in C, but the
        // typedef alias still has to exist by name).
        for def in &file.type_defs {
            if let CDecl::Struct { name, .. } | CDecl::TaggedUnion { name, .. } = def {
                self.line(&format!("typedef struct {} {};", name, name));
            }
        }
        if !file.type_defs.is_empty() {
            self.blank();
        }

        // Function-pointer typedefs, after the struct tags so a struct
        // can appear in a parameter or return type. Walk every CType in
        // the file, collect each unique `FnPtr` variant, and emit a
        // typedef so the
        // rest of the emitter can treat fn-pointer types as ordinary
        // named types (no `T (*name)(args)` weaving required).
        let fn_ptrs = collect_fn_ptr_types(file);
        if !fn_ptrs.is_empty() {
            for ty in &fn_ptrs {
                if let CType::FnPtr { params, ret } = ty {
                    let name = self.type_to_c_name(ty);
                    let params_str = if params.is_empty() {
                        "void".to_string()
                    } else {
                        params
                            .iter()
                            .map(|p| self.type_to_string(p))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    let decl = self.declare(ret, &format!("(*{name})({params_str})"));
                    self.line(&format!("typedef {decl};"));
                }
            }
            self.blank();
        }

        // Type definitions (full body)
        for def in &file.type_defs {
            let name = crate::lower::decl_name(def);
            let guard = guarded && file.shared_types.contains(name);
            if guard {
                self.line(&format!("#ifndef FC_TYPE_{name}"));
                self.line(&format!("#define FC_TYPE_{name}"));
            }
            self.emit_decl(def);
            if guard {
                self.line("#endif");
            }
            self.blank();
        }
    }

    fn emit_decl(&mut self, decl: &CDecl) {
        match decl {
            CDecl::Struct { name, fields } => {
                self.line(&format!("typedef struct {} {{", name));
                self.indent += 1;
                for field in fields {
                    let field_decl = self.declare(&field.ty, &field.name);
                    self.line(&format!("{field_decl};"));
                }
                if fields.is_empty() {
                    // C11 requires at least one member (an empty struct is a
                    // GNU extension, and MSVC rejects it): capability tokens
                    // and other field-less structs get a placeholder byte.
                    self.line(&format!("uint8_t {EMPTY_STRUCT_FIELD};"));
                }
                self.indent -= 1;
                self.line(&format!("}} {};", name));
            }
            CDecl::Typedef { name, ty } => {
                self.line(&format!("typedef {};", self.declare(ty, name)));
            }
            CDecl::TaggedUnion {
                name,
                tag_type,
                members,
            } => {
                self.line(&format!("typedef struct {} {{", name));
                self.indent += 1;
                self.line(&format!("{} tag;", tag_type));
                if !members.is_empty() {
                    self.line("union {");
                    self.indent += 1;
                    for (member, payload) in members {
                        let fields: Vec<String> = payload
                            .iter()
                            .enumerate()
                            .map(|(i, t)| format!("{};", self.declare(t, &format!("_{}", i))))
                            .collect();
                        self.line(&format!("struct {{ {} }} {};", fields.join(" "), member));
                    }
                    self.indent -= 1;
                    self.line("} as;");
                }
                self.indent -= 1;
                self.line(&format!("}} {};", name));
            }
            CDecl::Enum { name, variants } => {
                self.line(&format!("typedef enum {} {{", name));
                self.indent += 1;
                for (i, var) in variants.iter().enumerate() {
                    if i < variants.len() - 1 {
                        self.line(&format!("{},", var));
                    } else {
                        self.line(var);
                    }
                }
                self.indent -= 1;
                self.line(&format!("}} {};", name));
            }
        }
    }

    /// `static uint8_t name[] = "...";`: writable, static storage.
    fn emit_byte_buffer(&mut self, b: &crate::lower::CByteBuffer) {
        self.line(&format!(
            "static uint8_t {}[] = {};",
            b.name,
            self.expr_to_string(&CExpr::StringLit(b.value.clone()))
        ));
    }

    /// `static T name[N] = { ... };`: an `embed(...)` table, decoded from
    /// the file's little-endian elements (RFC 0026). Eight values per
    /// line; an empty table is a zeroed one-element array (C has no empty
    /// arrays) whose slice has length 0.
    fn emit_table(&mut self, t: &crate::lower::CTable) {
        if t.count == 0 {
            self.line(&format!(
                "static {};",
                self.declare(&CType::Array(Box::new(t.elem.clone()), 1), &t.name)
            ));
            return;
        }
        self.line(&format!(
            "static {} = {{",
            self.declare(&CType::Array(Box::new(t.elem.clone()), t.count), &t.name)
        ));
        let size = crate::embed::element_size(&t.scalars);
        let per_line = if t.record { 4 } else { 8 };
        let mut line = String::new();
        for (i, chunk) in t.data.chunks_exact(size).take(t.count).enumerate() {
            let mut at = 0;
            let mut vals = Vec::with_capacity(t.scalars.len());
            for s in &t.scalars {
                vals.push(s.c_literal(&chunk[at..at + s.bytes]));
                at += s.bytes;
            }
            if t.record {
                line.push_str(&format!("{{{}}}, ", vals.join(", ")));
            } else {
                line.push_str(&vals[0]);
                line.push_str(", ");
            }
            if (i + 1) % per_line == 0 || i + 1 == t.count {
                self.line(&format!("    {}", line.trim_end()));
                line.clear();
            }
        }
        self.line("};");
    }

    fn emit_const(&mut self, c: &CConst) {
        // `static T const name`: the trailing `const` qualifies the object
        // itself, so a pointer-typed const reads `const uint8_t* const`.
        // A struct value (a slice constant) is a brace initializer: a
        // compound literal is not a constant expression in ISO C (GCC's
        // `-Wpedantic` and MSVC reject it), also as an element of a
        // constant table (`arr(slice(u8), N)`, #233).
        let value = self.const_initializer(&c.value);
        self.line(&format!(
            "static {} = {};",
            self.declare(&c.ty, &format!("const {}", c.name)),
            value
        ));
    }

    /// The initializer of a `static` object: brace initializers for
    /// struct values and array elements, at any depth.
    fn const_initializer(&self, value: &CExpr) -> String {
        match value {
            CExpr::Compound { fields, .. } if !fields.is_empty() => format!(
                "{{ {} }}",
                fields
                    .iter()
                    .map(|(name, val)| format!(".{} = {}", name, self.const_initializer(val)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            CExpr::InitList(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|item| self.const_initializer(item))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => self.expr_to_string(other),
        }
    }

    fn emit_fn_proto(&mut self, proto: &crate::lower::CFnProto) {
        let params = if proto.params.is_empty() {
            "void".to_string()
        } else {
            let mut params = proto
                .params
                .iter()
                .map(|p| self.declare(&p.ty, &p.name))
                .collect::<Vec<_>>();
            if proto.variadic {
                params.push("...".to_string());
            }
            params.join(", ")
        };

        let decl = self.declare(&proto.return_type, &format!("{}({})", proto.name, params));
        self.line(&format!("{decl};"));
    }

    /// The comment above an `@export_checked` function's prototype in a
    /// header (RFC 0024): what the host must meet, and what happens when
    /// it does not.
    fn emit_checked_entry_doc(&mut self, def: &CFnDef) {
        if def.checked_entry.is_empty() {
            return;
        }
        self.line("/* Checked entry point (fastC @export_checked). The caller must meet");
        self.line(" * every precondition below. Each is checked on entry in every build,");
        self.line(" * at every verification level; a call that violates one does not run");
        self.line(" * the function: it prints the clause to stderr and aborts the process.");
        for clause in &def.checked_entry {
            // A clause can't end the comment early.
            self.line(&format!(" *   @requires({})", clause.replace("*/", "* /")));
        }
        self.line(" */");
    }

    fn emit_fn_forward_decl(&mut self, def: &CFnDef) {
        let params = if def.params.is_empty() {
            "void".to_string()
        } else {
            def.params
                .iter()
                .map(|p| self.declare(&p.ty, &p.name))
                .collect::<Vec<_>>()
                .join(", ")
        };

        // The user's `main` is emitted as `fc_user_main`; keep the
        // forward declaration in sync so the generated wrapper at
        // the bottom of the file can resolve it. See emit_fn_def.
        let decl_name = if def.name == "main" && def.params.is_empty() {
            "fc_user_main"
        } else {
            &def.name
        };

        let decl = self.declare(&def.return_type, &format!("{decl_name}({params})"));
        let linkage = match (self.unit_linkage, def.exported) {
            (true, false) => "FC_UNIT_INTERNAL ",
            _ => linkage(def),
        };
        self.line(&format!("{linkage}{decl};"));
    }

    fn emit_fn_def(&mut self, def: &CFnDef) {
        let params = if def.params.is_empty() {
            "void".to_string()
        } else {
            def.params
                .iter()
                .map(|p| self.declare(&p.ty, &p.name))
                .collect::<Vec<_>>()
                .join(", ")
        };

        // J1 source-map: emit `#line N "<file>"` immediately before
        // the fn definition so the C compiler propagates the .fc line
        // number into DWARF debug info. gdb/lldb users see fastC
        // lines for breakpoints + stack traces. Synthetic functions
        // (closures, generated glue) without a source line just skip
        // the directive — a `#line 0 "synthetic"` would mislead more
        // than it helps.
        if let (Some(line), Some(file)) = (def.source_line, def.source_file.as_deref()) {
            self.line(&format!(
                "#line {} \"{}\"",
                line,
                escape_c_string_path(file)
            ));
        }

        // Special-case the user's top-level `main`: rename to
        // `fc_user_main` and append a `int main(int argc, char** argv)`
        // wrapper that stashes argv into the runtime's globals before
        // invoking the user body. This is what makes `mod cli`'s
        // `count()` / `at(i)` work without changing fastC's `fn main()
        // -> i32` source signature.
        let is_user_main = def.name == "main" && def.params.is_empty();
        let emitted_name = if is_user_main {
            "fc_user_main"
        } else {
            &def.name
        };

        let decl = self.declare(&def.return_type, &format!("{emitted_name}({params})"));
        if !linkage(def).is_empty() {
            self.last_internal = Some(self.output.len() + 4 * self.indent);
        }
        self.line(&format!("{}{decl} {{", linkage(def)));
        self.indent += 1;

        let body_start = self.output.len();
        for stmt in &def.body {
            self.emit_stmt(stmt);
        }
        if let Some(bodies) = self.bodies.as_mut() {
            bodies.insert(def.name.clone(), self.output[body_start..].to_string());
        }

        self.indent -= 1;
        self.line("}");

        if is_user_main {
            self.line("");
            self.line("int main(int argc, char** argv) {");
            self.indent += 1;
            self.line("fc_args_init(argc, argv);");
            self.line("return fc_user_main();");
            self.indent -= 1;
            self.line("}");
        }
    }

    fn emit_stmt(&mut self, stmt: &CStmt) {
        match stmt {
            // Written as it was the first time, at the body's indentation.
            CStmt::Verbatim(v) => self.output.push_str(&v.text),
            CStmt::VarDecl { name, ty, init } => {
                // Handle array types specially: int arr[10] not int[10] arr
                let decl = self.declare(ty, name);
                if let Some(init) = init {
                    self.line(&format!("{} = {};", decl, self.expr_to_string(init)));
                } else {
                    self.line(&format!("{decl};"));
                }
            }
            CStmt::Assign { lhs, rhs } => {
                self.line(&format!(
                    "{} = {};",
                    self.expr_to_string(lhs),
                    self.expr_to_string(rhs)
                ));
            }
            CStmt::If { cond, then, else_ } => {
                // expr_to_string parenthesizes Binary/Paren expressions
                // already. Wrapping a parenthesized equality in another
                // pair of parens trips clang's `-Wparentheses-equality`
                // under `-Werror`, so reuse the existing outer parens
                // when present and only wrap bare expressions.
                self.line(&format!(
                    "if {} {{",
                    paren_cond(&self.expr_to_string(strip_parens(cond)))
                ));
                self.indent += 1;
                for s in then {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                // An else holding only another `if` is written `else if`.
                let mut rest = else_.as_ref();
                while let Some(else_stmts) = rest {
                    if let [CStmt::If { cond, then, else_ }] = else_stmts.as_slice() {
                        self.line(&format!(
                            "}} else if {} {{",
                            paren_cond(&self.expr_to_string(strip_parens(cond)))
                        ));
                        self.indent += 1;
                        for s in then {
                            self.emit_stmt(s);
                        }
                        self.indent -= 1;
                        rest = else_.as_ref();
                        continue;
                    }
                    self.line("} else {");
                    self.indent += 1;
                    for s in else_stmts {
                        self.emit_stmt(s);
                    }
                    self.indent -= 1;
                    break;
                }
                self.line("}");
            }
            CStmt::While { cond, body } => {
                self.line(&format!(
                    "while {} {{",
                    paren_cond(&self.expr_to_string(strip_parens(cond)))
                ));
                self.indent += 1;
                for s in body {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.line("}");
            }
            CStmt::For {
                init,
                cond,
                step,
                body,
            } => {
                let init_str = init
                    .as_ref()
                    .map(|s| self.stmt_to_inline_string(s))
                    .unwrap_or_default();
                let cond_str = cond
                    .as_ref()
                    .map(|e| self.expr_to_string(e))
                    .unwrap_or_default();
                let step_str = step
                    .as_ref()
                    .map(|e| self.expr_to_string(e))
                    .unwrap_or_default();

                self.line(&format!(
                    "for ({}; {}; {}) {{",
                    init_str, cond_str, step_str
                ));
                self.indent += 1;
                for s in body {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.line("}");
            }
            CStmt::Return(value) => {
                if let Some(v) = value {
                    self.line(&format!("return {};", self.expr_to_string(v)));
                } else {
                    self.line("return;");
                }
            }
            CStmt::Expr(expr) => {
                self.line(&format!("{};", self.expr_to_string(expr)));
            }
            CStmt::Block(stmts) => {
                self.line("{");
                self.indent += 1;
                for s in stmts {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.line("}");
            }
            CStmt::Goto(label) => {
                self.line(&format!("goto {};", label));
            }
            CStmt::TailCall { call, void } => {
                let call = self.expr_to_string(call);
                if *void {
                    // C Wpedantic objects to `return` of a void call, the
                    // only form `musttail` takes.
                    self.line("_Pragma(\"GCC diagnostic push\")");
                    self.line("_Pragma(\"GCC diagnostic ignored \\\"-Wpedantic\\\"\")");
                    self.line(&format!("FC_MUSTTAIL return {};", call));
                    self.line("_Pragma(\"GCC diagnostic pop\")");
                } else {
                    self.line(&format!("FC_MUSTTAIL return {};", call));
                }
            }
            CStmt::Label(label) => {
                // Labels are outdented
                let old_indent = self.indent;
                self.indent = 0;
                self.line(&format!("{}:", label));
                self.indent = old_indent;
            }
            CStmt::Switch {
                expr,
                cases,
                default,
            } => {
                self.line(&format!("switch ({}) {{", self.expr_to_string(expr)));
                self.indent += 1;
                for (value, stmts) in cases {
                    self.line(&format!("case {}:", self.expr_to_string(value)));
                    self.indent += 1;
                    for stmt in stmts {
                        self.emit_stmt(stmt);
                    }
                    self.indent -= 1;
                }
                if let Some(stmts) = default {
                    self.line("default:");
                    self.indent += 1;
                    for stmt in stmts {
                        self.emit_stmt(stmt);
                    }
                    self.indent -= 1;
                }
                self.indent -= 1;
                self.line("}");
            }
            CStmt::Break => {
                self.line("break;");
            }
            CStmt::Continue => {
                self.line("continue;");
            }
            CStmt::SourceMark { line, file } => {
                // J2: emitted at column 1 (no indentation) because
                // the C preprocessor requires `#` directives to start
                // the line. `Emitter::line` would normally apply the
                // current indent — push raw text to bypass that for
                // this one case.
                self.output.push_str(&format!(
                    "#line {} \"{}\"\n",
                    line,
                    escape_c_string_path(file)
                ));
            }
        }
    }

    fn stmt_to_inline_string(&self, stmt: &CStmt) -> String {
        match stmt {
            CStmt::VarDecl { name, ty, init } => {
                let decl = self.declare(ty, name);
                if let Some(init) = init {
                    format!("{} = {}", decl, self.expr_to_string(init))
                } else {
                    decl
                }
            }
            CStmt::Assign { lhs, rhs } => {
                format!(
                    "{} = {}",
                    self.expr_to_string(lhs),
                    self.expr_to_string(rhs)
                )
            }
            CStmt::Expr(expr) => self.expr_to_string(expr),
            _ => String::new(),
        }
    }

    fn expr_to_string(&self, expr: &CExpr) -> String {
        match expr {
            CExpr::IntLit(s) => c_int_literal(s),
            CExpr::FloatLit(s) => s.clone(),
            CExpr::BoolLit(b) => if *b { "true" } else { "false" }.to_string(),
            CExpr::StringLit(s) => c_string_literal(s),
            CExpr::Ident(name) => name.clone(),
            CExpr::Binary { op, lhs, rhs } => {
                format!(
                    "({} {} {})",
                    self.expr_to_string(lhs),
                    self.binop_to_string(*op),
                    self.expr_to_string(rhs)
                )
            }
            // `-2147483648`: MSVC types `2147483648` as `unsigned long`
            // and warns that negating it stays unsigned (C4146, an error
            // under `/WX`). The `int` minimum without a literal for it.
            CExpr::Unary {
                op: CUnaryOp::Neg,
                operand,
            } if matches!(operand.as_ref(), CExpr::IntLit(s) if s == "2147483648") => {
                "(-2147483647 - 1)".to_string()
            }
            CExpr::Unary { op, operand } => {
                format!(
                    "({}{})",
                    self.unaryop_to_string(*op),
                    self.expr_to_string(operand)
                )
            }
            CExpr::Call { func, args } => {
                let args_str = args
                    .iter()
                    .map(|a| self.expr_to_string(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{}({})", self.expr_to_string(func), args_str)
            }
            CExpr::Field { base, field } => {
                format!("{}.{}", self.expr_to_string(base), field)
            }
            CExpr::Deref(ptr) => {
                format!("(*{})", self.expr_to_string(ptr))
            }
            CExpr::AddrOf(val) => {
                format!("(&{})", self.expr_to_string(val))
            }
            CExpr::Index { base, index } => {
                format!(
                    "{}[{}]",
                    self.expr_to_string(base),
                    self.expr_to_string(index)
                )
            }
            CExpr::Cast { ty, expr } => {
                format!(
                    "(({}){})",
                    self.type_to_string(ty),
                    self.expr_to_string(expr)
                )
            }
            CExpr::SizeOf(ty) => format!("sizeof({})", self.type_to_string(ty)),
            CExpr::Paren(inner) => {
                format!("({})", self.expr_to_string(inner))
            }
            CExpr::InitList(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|v| self.expr_to_string(v))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            CExpr::Compound { ty, fields } => {
                let fields_str = fields
                    .iter()
                    .map(|(name, val)| format!(".{} = {}", name, self.expr_to_string(val)))
                    .collect::<Vec<_>>()
                    .join(", ");
                // `{ }` is C23; `{ 0 }` zero-initialises any struct in C11.
                let fields_str = if fields_str.is_empty() {
                    "0".to_string()
                } else {
                    fields_str
                };
                format!("(({}){{ {} }})", self.type_to_string(ty), fields_str)
            }
        }
    }

    fn type_to_string(&self, ty: &CType) -> String {
        match ty {
            CType::Void => "void".to_string(),
            CType::Bool => "bool".to_string(),
            CType::Int8 => "int8_t".to_string(),
            CType::Int16 => "int16_t".to_string(),
            CType::Int32 => "int32_t".to_string(),
            CType::Int64 => "int64_t".to_string(),
            CType::UInt8 => "uint8_t".to_string(),
            CType::UInt16 => "uint16_t".to_string(),
            CType::UInt32 => "uint32_t".to_string(),
            CType::UInt64 => "uint64_t".to_string(),
            CType::Float | CType::FloatIeee => "float".to_string(),
            CType::Double | CType::DoubleIeee => "double".to_string(),
            CType::SizeT => "size_t".to_string(),
            CType::PtrDiffT => "ptrdiff_t".to_string(),
            // A pointer to an array needs C's inside-out declarator
            // syntax (`const int32_t (*)[4]`), as does an array of
            // arrays (`int32_t[2][3]`, outermost size first).
            CType::Ptr(_) | CType::ConstPtr(_) | CType::Array(..) if needs_declarator(ty) => {
                self.declarator(ty, String::new(), false)
            }
            CType::Ptr(inner) => format!("{}*", self.type_to_string(inner)),
            CType::ConstPtr(inner) => format!("const {}*", self.type_to_string(inner)),
            CType::Array(..) => self.declarator(ty, String::new(), false),
            CType::Slice(_) | CType::Opt(_) | CType::Res(_, _) => {
                crate::lower::generic_struct_name(ty).unwrap_or_default()
            }
            CType::Named(name) => name.clone(),
            CType::FnPtr { .. } => self.type_to_c_name(ty),
        }
    }

    /// Get a simplified C type name for use in typedefs (slices, opt,
    /// res, fn pointers). Shares the lowering's naming so a generic
    /// struct's uses and its definition always agree.
    fn type_to_c_name(&self, ty: &CType) -> String {
        crate::lower::Lower::c_type_to_name(ty)
    }

    /// `ty` declared as `name`: `int32_t x[4]` for an array, `const
    /// int32_t (*a)[4]` for a pointer to one, `int32_t (*f(void))[4]`
    /// for a function returning one (`name` is then `f(void)`). Types
    /// with no pointer-to-array part keep the plain `T name` spelling.
    fn declare(&self, ty: &CType, name: &str) -> String {
        if needs_declarator(ty) {
            return self.declarator(ty, name.to_string(), false);
        }
        let mut base = ty;
        let mut suffix = String::new();
        while let CType::Array(inner, size) = base {
            suffix.push_str(&format!("[{size}]"));
            base = inner;
        }
        format!("{} {}{}", self.type_to_string(base), name, suffix)
    }

    /// C's inside-out declarator for `ty` around `inner` (a name, or
    /// empty for a type name as in a cast). `konst` carries a `const`
    /// pointee down to the base type, as `const T*` spells it.
    fn declarator(&self, ty: &CType, inner: String, konst: bool) -> String {
        match ty {
            CType::Ptr(t) => self.declarator(t, format!("*{inner}"), konst),
            CType::ConstPtr(t) => self.declarator(t, format!("*{inner}"), true),
            CType::Array(t, size) => {
                let inner = if inner.starts_with('*') {
                    format!("({inner})")
                } else {
                    inner
                };
                self.declarator(t, format!("{inner}[{size}]"), konst)
            }
            base => {
                let qual = if konst { "const " } else { "" };
                let base = self.type_to_string(base);
                if inner.is_empty() || inner.starts_with('[') {
                    format!("{qual}{base}{inner}")
                } else {
                    format!("{qual}{base} {inner}")
                }
            }
        }
    }

    fn binop_to_string(&self, op: CBinOp) -> &'static str {
        match op {
            CBinOp::Add => "+",
            CBinOp::Sub => "-",
            CBinOp::Mul => "*",
            CBinOp::Div => "/",
            CBinOp::Mod => "%",
            CBinOp::Eq => "==",
            CBinOp::Ne => "!=",
            CBinOp::Lt => "<",
            CBinOp::Le => "<=",
            CBinOp::Gt => ">",
            CBinOp::Ge => ">=",
            CBinOp::And => "&&",
            CBinOp::Or => "||",
            CBinOp::BitAnd => "&",
            CBinOp::BitOr => "|",
            CBinOp::BitXor => "^",
            CBinOp::Shl => "<<",
            CBinOp::Shr => ">>",
        }
    }

    fn unaryop_to_string(&self, op: CUnaryOp) -> &'static str {
        match op {
            CUnaryOp::Neg => "-",
            CUnaryOp::Not => "!",
            CUnaryOp::BitNot => "~",
        }
    }

    fn line(&mut self, s: &str) {
        for _ in 0..self.indent {
            self.output.push_str("    ");
        }
        self.output.push_str(s);
        self.output.push('\n');
    }

    fn blank(&mut self) {
        self.output.push('\n');
    }
}

impl Default for Emitter {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether `ty` has an array under a pointer, which C can only spell
/// with a parenthesized declarator: `int32_t (*p)[4]`, not
/// `int32_t[4]* p`.
fn needs_declarator(ty: &CType) -> bool {
    fn walk(ty: &CType, under_ptr: bool) -> bool {
        match ty {
            CType::Ptr(t) | CType::ConstPtr(t) => walk(t, true),
            CType::Array(t, _) => under_ptr || walk(t, under_ptr),
            _ => false,
        }
    }
    walk(ty, false)
}

/// Include-guard macro for a header named after `module_name`: every
/// character that can't appear in a C identifier becomes `_`, and a
/// leading digit (`07_optionals`) gets an `H_` prefix.
fn header_guard(module_name: &str) -> String {
    let mut guard: String = module_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    if guard.is_empty() || guard.starts_with(|c: char| c.is_ascii_digit()) {
        guard.insert_str(0, "H_");
    }
    guard.push_str("_H");
    guard
}

/// Escape a filesystem path for safe embedding in a C `#line N "..."`
/// directive. C string syntax wants `\` and `"` escaped; on Windows
/// paths typically contain `\` so we double them. Everything else
/// passes through untouched — the C preprocessor accepts UTF-8.
fn escape_c_string_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// Peel redundant `CExpr::Paren` layers off a condition. `paren_cond`
/// supplies the one pair `if`/`while` need; any more trips clang's
/// `-Wparentheses-equality` (e.g. `if ((y == 0))`) under `-Werror`.
fn strip_parens(e: &CExpr) -> &CExpr {
    match e {
        CExpr::Paren(inner) => strip_parens(inner),
        other => other,
    }
}

/// Wrap an `if`/`while` condition in parens, reusing the expression's own
/// outer parens when it already produced a parenthesized form. Avoids the
/// `if ((x == y))` double-paren pattern that trips clang's
/// `-Wparentheses-equality` warning under `-Werror`.
fn paren_cond(cond_str: &str) -> String {
    if is_fully_parenthesized(cond_str) {
        cond_str.to_string()
    } else {
        format!("({})", cond_str)
    }
}

/// True when the string's first `(` closes at its last character, so
/// `(a == b)` qualifies but `(*p).f(x)` and `(a) + (b)` don't. Parens
/// inside string / char literals are skipped.
fn is_fully_parenthesized(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'(') || bytes.last() != Some(&b')') {
        return false;
    }
    let mut depth = 0usize;
    let mut in_str: Option<u8> = None;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_str = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => in_str = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return i == bytes.len() - 1;
                }
            }
            _ => {}
        }
    }
    false
}

/// Walk every `CType` in the file and return the unique `FnPtr` variants
/// in a deterministic order. Used by the emitter to synthesize typedefs
/// at the top of the output.
fn collect_fn_ptr_types(file: &CFile) -> Vec<CType> {
    use std::collections::BTreeSet;

    let mut acc = BTreeSet::new();
    let mut store = Vec::new();

    for decl in file.forward_decls.iter().chain(file.type_defs.iter()) {
        match decl {
            CDecl::Struct { fields, .. } => {
                for f in fields {
                    fnptr_walk_type(&f.ty, &mut acc, &mut store);
                }
            }
            CDecl::Typedef { ty, .. } => fnptr_walk_type(ty, &mut acc, &mut store),
            CDecl::TaggedUnion { members, .. } => {
                for t in members.iter().flat_map(|(_, p)| p) {
                    fnptr_walk_type(t, &mut acc, &mut store);
                }
            }
            CDecl::Enum { .. } => {}
        }
    }
    for proto in &file.fn_protos {
        for p in &proto.params {
            fnptr_walk_type(&p.ty, &mut acc, &mut store);
        }
        fnptr_walk_type(&proto.return_type, &mut acc, &mut store);
    }
    for def in &file.fn_defs {
        for p in &def.params {
            fnptr_walk_type(&p.ty, &mut acc, &mut store);
        }
        fnptr_walk_type(&def.return_type, &mut acc, &mut store);
        for s in &def.body {
            fnptr_walk_stmt(s, &mut acc, &mut store);
        }
    }

    store
}

/// The function-pointer types a body names, in the order
/// [`collect_fn_ptr_types`] meets them: what a
/// [`crate::lower::Verbatim`] body records for it.
pub(crate) fn body_fn_ptrs(body: &[CStmt]) -> Vec<CType> {
    let mut acc = std::collections::BTreeSet::new();
    let mut store = Vec::new();
    for s in body {
        fnptr_walk_stmt(s, &mut acc, &mut store);
    }
    store
}

fn fnptr_walk_type(
    ty: &CType,
    acc: &mut std::collections::BTreeSet<String>,
    store: &mut Vec<CType>,
) {
    match ty {
        CType::FnPtr { params, ret } => {
            // Recurse first so nested fn-ptr typedefs are collected
            // before any that depend on them.
            for p in params {
                fnptr_walk_type(p, acc, store);
            }
            fnptr_walk_type(ret, acc, store);
            // Key by the debug representation; FnPtr doesn't impl Eq/Hash
            // but Debug is sufficient for dedup.
            let key = format!("{:?}", ty);
            if acc.insert(key) {
                store.push(ty.clone());
            }
        }
        CType::Ptr(inner)
        | CType::ConstPtr(inner)
        | CType::Slice(inner)
        | CType::Opt(inner)
        | CType::Array(inner, _) => fnptr_walk_type(inner, acc, store),
        CType::Res(a, b) => {
            fnptr_walk_type(a, acc, store);
            fnptr_walk_type(b, acc, store);
        }
        _ => {}
    }
}

fn fnptr_walk_stmt(
    stmt: &CStmt,
    acc: &mut std::collections::BTreeSet<String>,
    store: &mut Vec<CType>,
) {
    match stmt {
        CStmt::VarDecl { ty, .. } => fnptr_walk_type(ty, acc, store),
        CStmt::If { then, else_, .. } => {
            for s in then {
                fnptr_walk_stmt(s, acc, store);
            }
            if let Some(b) = else_ {
                for s in b {
                    fnptr_walk_stmt(s, acc, store);
                }
            }
        }
        CStmt::While { body, .. } => {
            for s in body {
                fnptr_walk_stmt(s, acc, store);
            }
        }
        CStmt::For { init, body, .. } => {
            if let Some(b) = init {
                fnptr_walk_stmt(b, acc, store);
            }
            for s in body {
                fnptr_walk_stmt(s, acc, store);
            }
        }
        CStmt::Block(b) => {
            for s in b {
                fnptr_walk_stmt(s, acc, store);
            }
        }
        CStmt::Switch { cases, default, .. } => {
            for (_, body) in cases {
                for s in body {
                    fnptr_walk_stmt(s, acc, store);
                }
            }
            if let Some(b) = default {
                for s in b {
                    fnptr_walk_stmt(s, acc, store);
                }
            }
        }
        CStmt::Verbatim(v) => {
            for t in &v.fn_ptrs {
                fnptr_walk_type(t, acc, store);
            }
        }
        _ => {}
    }
}

/// Render `s` as a C string literal. Printable ASCII passes through;
/// everything else (control characters, non-ASCII UTF-8 bytes) becomes a
/// three-digit octal escape, which, unlike `\x`, can't swallow a
/// following hex-digit character. Rust's `escape_default` would produce
/// `\u{e9}`, which C rejects.
fn c_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut prev = 0u8;
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            // `??x` trigraph sequences are still live in C11; break them.
            b'?' if prev == b'?' => out.push_str("\\?"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{:03o}", b)),
        }
        prev = b;
    }
    out.push('"');
    out
}

/// Every identifier `e` mentions.
fn idents_in_expr(e: &CExpr, acc: &mut std::collections::HashSet<String>) {
    match e {
        CExpr::Ident(name) => {
            acc.insert(name.clone());
        }
        CExpr::Binary { lhs, rhs, .. } => {
            idents_in_expr(lhs, acc);
            idents_in_expr(rhs, acc);
        }
        CExpr::Unary { operand, .. } => idents_in_expr(operand, acc),
        CExpr::Call { func, args } => {
            idents_in_expr(func, acc);
            for a in args {
                idents_in_expr(a, acc);
            }
        }
        CExpr::Field { base, .. } => idents_in_expr(base, acc),
        CExpr::Deref(x) | CExpr::AddrOf(x) | CExpr::Paren(x) => idents_in_expr(x, acc),
        CExpr::Index { base, index } => {
            idents_in_expr(base, acc);
            idents_in_expr(index, acc);
        }
        CExpr::Cast { expr, .. } => idents_in_expr(expr, acc),
        CExpr::Compound { fields, .. } => {
            for (_, v) in fields {
                idents_in_expr(v, acc);
            }
        }
        CExpr::InitList(items) => {
            for v in items {
                idents_in_expr(v, acc);
            }
        }
        CExpr::IntLit(_)
        | CExpr::FloatLit(_)
        | CExpr::BoolLit(_)
        | CExpr::StringLit(_)
        | CExpr::SizeOf(_) => {}
    }
}

/// Every identifier referenced from a function body.
fn collect_used_idents(file: &CFile) -> std::collections::HashSet<String> {
    use std::collections::HashSet;

    let mut acc = HashSet::new();
    for def in &file.fn_defs {
        used_idents_in(&def.body, &mut acc);
    }
    acc
}

/// [`collect_used_idents`] of one body.
pub(crate) fn used_idents_in(body: &[CStmt], acc: &mut std::collections::HashSet<String>) {
    for s in body {
        used_walk_stmt(s, acc);
    }
}

/// The identifiers [`collect_used_idents`] finds in a body, sorted: what a
/// [`crate::lower::Verbatim`] body records for it.
pub(crate) fn body_used_idents(body: &[CStmt]) -> Vec<String> {
    let mut acc = std::collections::HashSet::new();
    used_idents_in(body, &mut acc);
    let mut v: Vec<String> = acc.into_iter().collect();
    v.sort();
    v
}

fn used_walk_stmt(s: &CStmt, acc: &mut std::collections::HashSet<String>) {
    match s {
        CStmt::VarDecl { init, .. } => {
            if let Some(e) = init {
                idents_in_expr(e, acc);
            }
        }
        CStmt::Assign { lhs, rhs } => {
            idents_in_expr(lhs, acc);
            idents_in_expr(rhs, acc);
        }
        CStmt::If { cond, then, else_ } => {
            idents_in_expr(cond, acc);
            for s in then.iter().chain(else_.iter().flatten()) {
                used_walk_stmt(s, acc);
            }
        }
        CStmt::While { cond, body } => {
            idents_in_expr(cond, acc);
            for s in body {
                used_walk_stmt(s, acc);
            }
        }
        CStmt::For {
            init,
            cond,
            step,
            body,
        } => {
            if let Some(i) = init {
                used_walk_stmt(i, acc);
            }
            for e in cond.iter().chain(step.iter()) {
                idents_in_expr(e, acc);
            }
            for s in body {
                used_walk_stmt(s, acc);
            }
        }
        CStmt::Return(Some(e)) | CStmt::Expr(e) | CStmt::TailCall { call: e, .. } => {
            idents_in_expr(e, acc)
        }
        CStmt::Block(body) => {
            for s in body {
                used_walk_stmt(s, acc);
            }
        }
        CStmt::Switch {
            expr,
            cases,
            default,
        } => {
            idents_in_expr(expr, acc);
            for (v, body) in cases {
                idents_in_expr(v, acc);
                for s in body {
                    used_walk_stmt(s, acc);
                }
            }
            for s in default.iter().flatten() {
                used_walk_stmt(s, acc);
            }
        }
        CStmt::Verbatim(v) => acc.extend(v.used.iter().cloned()),
        CStmt::Return(None)
        | CStmt::Goto(_)
        | CStmt::Label(_)
        | CStmt::Break
        | CStmt::Continue
        | CStmt::SourceMark { .. } => {}
    }
}

/// An integer literal that C reads with the value fastC means (#206). C
/// gives an unsuffixed decimal literal the first signed type that holds
/// it, so one above `INT64_MAX` has no type ("integer constant is so
/// large that it is unsigned", an error under `-Werror` and with MSVC's
/// `/WX`): it gets a `ULL` suffix. `INT64_MIN` has no literal at all
/// (`-9223372036854775808` negates an out-of-range constant), so it is
/// written as `(-9223372036854775807LL - 1)`.
fn c_int_literal(s: &str) -> String {
    match s.parse::<i128>() {
        Ok(v) if v > i64::MAX as i128 => format!("{}ULL", v),
        Ok(v) if v == i64::MIN as i128 => "(-9223372036854775807LL - 1)".to_string(),
        _ => s.to_string(),
    }
}

/// What a program with floats needs from the C compiler (RFC 0020): IEEE
/// 754 arithmetic evaluated in the type itself (`FLT_EVAL_METHOD == 0`, so
/// no x87 excess precision), no fast-math, and no contraction of `a * b +
/// c` into a fused multiply-add (which rounds once instead of twice).
/// `fastc build` passes `-ffp-contract=off` to gcc and clang; the pragmas
/// cover a compiler invoked by hand. `docs/language.md` lists the flags.
pub(crate) const FC_IEEE_CHECKS: &str = "\
/* IEEE 754 floats (RFC 0020): the verifier's model of this program's
 * floats needs these compiler settings. */
#if defined(__FAST_MATH__) || (defined(__FINITE_MATH_ONLY__) && __FINITE_MATH_ONLY__) || \\
    defined(_M_FP_FAST)
#error \"fastC floats follow IEEE 754: compile without -ffast-math, -Ofast, -ffinite-math-only or /fp:fast\"
#endif
#if defined(FLT_EVAL_METHOD) && FLT_EVAL_METHOD != 0 && FLT_EVAL_METHOD != -1
#error \"fastC floats need FLT_EVAL_METHOD == 0 (on 32-bit x86: -msse2 -mfpmath=sse)\"
#endif
#if defined(__clang__)
#pragma STDC FP_CONTRACT OFF
#elif defined(__GNUC__)
#pragma GCC optimize(\"fp-contract=off\")
#elif defined(_MSC_VER)
#pragma fp_contract(off)
#endif

";

/// Does the C text use a floating type (`float` or `double` as a word)?
fn uses_floats(c: &str) -> bool {
    let word = |w: &str| {
        c.match_indices(w).any(|(i, _)| {
            let before = c[..i].chars().next_back();
            let after = c[i + w.len()..].chars().next();
            let ident =
                |ch: Option<char>| ch.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
            !ident(before) && !ident(after)
        })
    };
    word("double") || word("float")
}
