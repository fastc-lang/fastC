//! The C of a program split into translation units (RFC 0015 phase 3):
//! one per source file of the program, so after an edit the C compiler
//! recompiles the units that changed, in parallel, and links.
//!
//! - **A shared header** every unit includes: the includes, every type,
//!   the constants (`static`, as in the single file: a header's unused
//!   `static const` does not warn), the `bytes("...")` buffers as `extern`
//!   declarations, the prototypes of the program's extern functions and a
//!   declaration of every function.
//! - **One unit per source file** (the entry file, each module file, the
//!   prelude): the definitions of the functions lowered from it, sorted by
//!   name as in the single file, with their `#line` directives. A
//!   function with no source line (generated glue) goes to a unit of its
//!   own. A monomorphized function goes with its generic.
//! - **A data unit** defining the `bytes("...")` buffers, so each has one
//!   definition, as in the single file.
//!
//! The single file gives every function outside a library's interface
//! internal linkage (`FC_INTERNAL`, `static`, #307). A unit may call a
//! function another defines, so in the units those are `FC_UNIT_INTERNAL`
//! instead (the runtime header): external linkage, hidden visibility where
//! the object format has it. Nothing is renamed. Only an executable's dev
//! build is split: a library's C, whose non-interface functions must stay
//! internal, is the single file. The single file is still written, byte
//! for byte as before.

use std::collections::BTreeMap;

use super::{Emitter, collect_used_idents, idents_in_expr};
use crate::lower::CFile;

/// The units of a program: its shared header and its `.c` files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Units {
    /// The shared header: file name and text.
    pub header: (String, String),
    /// `(file name, text)` of each unit, sorted by name.
    pub units: Vec<(String, String)>,
}

/// Unit file names for the source files `sources` (`None`: generated
/// code): `u_<stem>.c`, the file's stem made a C identifier, numbered
/// `u_<stem>_<k>.c` in path order when files share a stem. Names depend
/// only on the paths' order and stems, not on where the project is.
fn unit_names(
    sources: &std::collections::BTreeSet<Option<&str>>,
) -> BTreeMap<Option<String>, String> {
    let stem_of = |source: &str| -> String {
        std::path::Path::new(source)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let mut by_stem: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for s in sources.iter().flatten() {
        by_stem.entry(stem_of(s)).or_default().push(s);
    }
    let mut out = BTreeMap::new();
    out.insert(None, "fc_generated.c".to_string());
    for (stem, paths) in by_stem {
        for (k, p) in paths.iter().enumerate() {
            let name = if paths.len() == 1 {
                format!("u_{}.c", stem)
            } else {
                format!("u_{}_{}.c", stem, k)
            };
            out.insert(Some(p.to_string()), name);
        }
    }
    out
}

impl Emitter {
    /// [`Emitter::emit`], and the same program split into units (see the
    /// module docs). `stem` names the header (`<stem>_units.h`). The single
    /// file is the one `emit` gives.
    pub fn emit_split(&mut self, file: &CFile, stem: &str) -> (String, Units) {
        self.def_ranges = Some(Vec::new());
        let single = self.emit(file);
        let ranges = self.def_ranges.take().unwrap_or_default();

        // The definitions in emission order (sorted by name), grouped by
        // the unit of their source file.
        let mut defs: Vec<&crate::lower::CFnDef> = file.fn_defs.iter().collect();
        defs.sort_by_key(|f| &f.name);
        let sources: std::collections::BTreeSet<Option<&str>> =
            defs.iter().map(|d| d.source_file.as_deref()).collect();
        let names = unit_names(&sources);
        // A function one unit defines may be called from another: what the
        // single file makes `FC_INTERNAL` (`static`) is `FC_UNIT_INTERNAL`
        // here, external linkage with hidden visibility.
        let mut by_unit: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (def, (range, internal)) in defs.iter().zip(&ranges) {
            let text = match internal {
                Some(at) => format!(
                    "{}FC_UNIT_INTERNAL {}",
                    &single[range.start..*at],
                    &single[*at + "FC_INTERNAL ".len()..range.end]
                ),
                None => single[range.clone()].to_string(),
            };
            by_unit
                .entry(names[&def.source_file.clone()].clone())
                .or_default()
                .push(text);
        }

        let header_name = format!("{}_units.h", stem);
        let header = self.emit_units_header(file, &header_name);
        let prologue = format!(
            "/* Generated by fastc - do not edit */\n#include \"{}\"\n\n",
            header_name
        );
        let mut units: Vec<(String, String)> = by_unit
            .into_iter()
            .map(|(name, texts)| (name, format!("{}{}", prologue, texts.join("\n"))))
            .collect();
        // The runtime's state and the `bytes("...")` buffers, defined once.
        let buffers = used_buffers(file);
        {
            let mut data = format!(
                "/* Generated by fastc - do not edit */\n#define FC_RUNTIME_STATE_DEFINE 1\n#include \"{}\"\n\n",
                header_name
            );
            for b in file
                .byte_buffers
                .iter()
                .filter(|b| buffers.contains(&b.name))
            {
                let value = self.expr_to_string(&crate::lower::CExpr::StringLit(b.value.clone()));
                data.push_str(&format!("uint8_t {}[] = {};\n", b.name, value));
            }
            units.push(("fc_data.c".to_string(), data));
        }
        units.sort();
        (
            single,
            Units {
                header: (header_name, header),
                units,
            },
        )
    }

    /// The shared header of [`Emitter::emit_split`].
    fn emit_units_header(&mut self, file: &CFile, name: &str) -> String {
        self.output.clear();
        let guard = super::header_guard(name.trim_end_matches(".h"));
        self.line("/* Generated by fastc - do not edit */");
        self.line(&format!("#ifndef {}", guard));
        self.line(&format!("#define {}", guard));
        self.blank();
        // The runtime's process-wide state is shared by every unit and
        // defined once, in the data unit (see `fastc_runtime.h`).
        self.line("#define FC_SPLIT_UNITS 1");
        let mut includes = file.includes.clone();
        includes.sort();
        for inc in &includes {
            self.line(&format!("#include {}", inc));
        }
        self.blank();
        self.emit_type_section(file, false);

        let used = collect_used_idents(file);
        let buffers = used_buffers(file);
        let mut any = false;
        for b in file
            .byte_buffers
            .iter()
            .filter(|b| buffers.contains(&b.name))
        {
            self.line(&format!("extern uint8_t {}[];", b.name));
            any = true;
        }
        for c in file.consts.iter().filter(|c| used.contains(&c.name)) {
            self.emit_const(c);
            any = true;
        }
        if any {
            self.blank();
        }
        for proto in &file.fn_protos {
            self.emit_fn_proto(proto);
        }
        if !file.fn_protos.is_empty() {
            self.blank();
        }
        let mut defs: Vec<_> = file.fn_defs.iter().collect();
        defs.sort_by_key(|f| &f.name);
        self.unit_linkage = true;
        for def in &defs {
            self.emit_fn_forward_decl(def);
        }
        self.unit_linkage = false;
        self.blank();
        self.line(&format!("#endif /* {} */", guard));
        std::mem::take(&mut self.output)
    }
}

/// The `bytes("...")` buffers the single file emits: those the code or a
/// used constant points to.
fn used_buffers(file: &CFile) -> std::collections::HashSet<String> {
    let used = collect_used_idents(file);
    let mut buffers = used.clone();
    for c in file.consts.iter().filter(|c| used.contains(&c.name)) {
        idents_in_expr(&c.value, &mut buffers);
    }
    file.byte_buffers
        .iter()
        .filter(|b| buffers.contains(&b.name))
        .map(|b| b.name.clone())
        .collect()
}
