//! Which file a span belongs to (#42, #43).
//!
//! The module loader merges every module file into the entry file's
//! AST, and the driver prepends the prelude. Spans are plain byte
//! ranges, so to keep them apart each file other than the entry file is
//! parsed at its own *base* offset: the entry file's spans start at 0,
//! module files are laid out one after another from [`MODULE_BASE`], and
//! the prelude starts at [`PRELUDE_BASE`]. [`SourceFiles`] records each
//! file's base, path and text, so a span can be mapped back to the file
//! it came from and to an offset inside that file: diagnostics name the
//! right file and line, and `#line` directives in the generated C name
//! the module file, or `<prelude>`.

use crate::lexer::Span;

/// Where module files start. The entry file must be smaller than this.
pub const MODULE_BASE: usize = 1 << 28;

/// Where the prelude starts. All module files together must fit between
/// [`MODULE_BASE`] and this.
pub const PRELUDE_BASE: usize = 1 << 30;

/// The name the prelude's spans are reported under.
pub const PRELUDE_FILE: &str = "<prelude>";

/// The span offsets a module file of `len` bytes takes, its end-of-file
/// position included ([`SourceFiles::next_module_base`]).
fn module_slot(len: usize) -> usize {
    (len + 1 + len / 4).next_power_of_two().max(4096)
}

/// One file parsed at a base offset.
#[derive(Debug, Clone)]
pub struct SourceFile {
    /// Offset of the file's first byte in the merged AST's spans.
    pub base: usize,
    /// Path of the file, as the loader found it (or [`PRELUDE_FILE`]).
    pub path: String,
    /// The file's text.
    pub text: String,
}

impl SourceFile {
    /// True when `offset` (a merged-AST offset) is in this file,
    /// including the end-of-file position.
    pub fn contains(&self, offset: usize) -> bool {
        offset >= self.base && offset - self.base <= self.text.len()
    }
}

/// Every file parsed at a base offset other than 0 (the entry file).
#[derive(Debug, Clone, Default)]
pub struct SourceFiles {
    files: Vec<SourceFile>,
}

impl SourceFiles {
    /// Only on the lowerer's copy, after resolving files and retaining
    /// the original paths for diagnostics.
    pub(crate) fn use_basenames(&mut self) {
        for file in &mut self.files {
            if let Some(name) = std::path::Path::new(&file.path).file_name() {
                file.path = name.to_string_lossy().into_owned();
            }
        }
    }

    /// The base offset the next module file gets. Each file gets a slot
    /// of a power of two, at least 4 KiB and at least 1.25 times its
    /// length, so an edit that changes a file's length rarely moves the
    /// files loaded after it: their spans stay where they were, which a
    /// compiler service keeps parsed files and decoded records by (RFC
    /// 0015, #231).
    pub fn next_module_base(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.base < PRELUDE_BASE)
            .map(|f| f.base + module_slot(f.text.len()))
            .max()
            .unwrap_or(MODULE_BASE)
    }

    /// Record a file parsed at `base`.
    pub fn add(&mut self, base: usize, path: impl Into<String>, text: impl Into<String>) {
        self.files.push(SourceFile {
            base,
            path: path.into(),
            text: text.into(),
        });
    }

    /// Record the prelude, parsed at [`PRELUDE_BASE`].
    pub fn add_prelude(&mut self) {
        if !self.files.iter().any(|f| f.base == PRELUDE_BASE) {
            self.add(PRELUDE_BASE, PRELUDE_FILE, crate::prelude::PRELUDE_SRC);
        }
    }

    /// Append the files of `other`.
    pub fn extend(&mut self, other: SourceFiles) {
        self.files.extend(other.files);
    }

    /// The file a merged-AST offset belongs to; `None` for the entry
    /// file.
    pub fn locate(&self, offset: usize) -> Option<&SourceFile> {
        if offset < MODULE_BASE {
            return None;
        }
        self.files.iter().find(|f| f.contains(offset))
    }

    /// `span` relative to the file it belongs to, with that file.
    /// `None` for a span in the entry file.
    pub fn relative(&self, span: &Span) -> Option<(&SourceFile, Span)> {
        let file = self.locate(span.start)?;
        let end = span.end.max(span.start).min(file.base + file.text.len());
        Some((file, span.start - file.base..end - file.base))
    }

    /// The recorded files.
    pub fn iter(&self) -> impl Iterator<Item = &SourceFile> {
        self.files.iter()
    }

    /// True when no file other than the entry file is recorded.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

thread_local! {
    /// The files of the compilation running on this thread, for the few
    /// passes that read source text by span and only get the entry
    /// file's text (P10's function-size rule). Set by [`with_files`].
    static CURRENT: std::cell::RefCell<SourceFiles> = std::cell::RefCell::default();
}

/// Run `f` with `files` as the current compilation's files (see
/// [`text_of`]).
pub fn with_files<R>(files: &SourceFiles, f: impl FnOnce() -> R) -> R {
    let prev = CURRENT.with(|c| c.replace(files.clone()));
    let out = f();
    CURRENT.with(|c| *c.borrow_mut() = prev);
    out
}

/// The text of `span`: in `source` (the entry file) or, inside
/// [`with_files`], in the module file or prelude it belongs to.
pub fn text_of(source: &str, span: &Span) -> Option<String> {
    if span.start < MODULE_BASE {
        return source.get(span.clone()).map(str::to_string);
    }
    CURRENT.with(|c| {
        let files = c.borrow();
        let (file, rel) = files.relative(span)?;
        file.text.get(rel).map(str::to_string)
    })
}

/// The range of offsets of the file holding `offset`, inside
/// [`with_files`]: a module file's or the prelude's, or `0..MODULE_BASE`
/// for the entry file.
pub fn file_range(offset: usize) -> Option<Span> {
    if offset < MODULE_BASE {
        return Some(0..MODULE_BASE);
    }
    CURRENT.with(|c| {
        let files = c.borrow();
        let file = files.locate(offset)?;
        Some(file.base..file.base + file.text.len())
    })
}

/// A span for a diagnostic built against `source` (the entry file's
/// text): kept when it lies in `source`, or starts in a module file or
/// the prelude (at or past [`MODULE_BASE`]), where
/// [`crate::diag::CompileError::relocate`] maps it to its own file and
/// line; anything else becomes `0..0` so the renderer never fails.
pub fn clamp_span(span: &Span, source: &str) -> Span {
    if span.start > span.end {
        return 0..0;
    }
    if span.end <= source.len() || span.start >= MODULE_BASE {
        span.clone()
    } else {
        0..0
    }
}

/// Shift every token span of a file parsed at `base`.
pub fn shift_tokens(tokens: &mut [crate::lexer::Spanned<crate::lexer::Token>], base: usize) {
    if base == 0 {
        return;
    }
    for t in tokens {
        t.span = t.span.start + base..t.span.end + base;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_module_and_prelude_spans() {
        let mut files = SourceFiles::default();
        let base = files.next_module_base();
        assert_eq!(base, MODULE_BASE);
        files.add(base, "src/a.fc", "fn a() {}\n");
        let b = files.next_module_base();
        assert_eq!(b, MODULE_BASE + 4096);
        // A slot has room to grow: a longer `a.fc` would not move `b.fc`.
        assert_eq!(module_slot(10), module_slot(3000));
        assert_eq!(module_slot(25_000), 32_768);
        files.add(b, "src/b.fc", "fn b() {}\n");
        files.add_prelude();
        assert!(files.locate(5).is_none());
        let (f, s) = files.relative(&(b + 3..b + 4)).unwrap();
        assert_eq!((f.path.as_str(), s), ("src/b.fc", 3..4));
        let (f, s) = files
            .relative(&(PRELUDE_BASE + 1..PRELUDE_BASE + 2))
            .unwrap();
        assert_eq!((f.path.as_str(), s), (PRELUDE_FILE, 1..2));
    }
}
