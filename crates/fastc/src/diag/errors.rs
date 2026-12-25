//! Error types for FastC compilation
#![allow(unused_assignments)]

use miette::{Diagnostic, NamedSource};
use thiserror::Error;

use crate::lexer::Span;

/// Main compilation error type
#[derive(Debug, Error, Diagnostic)]
pub enum CompileError {
    #[error("Parse error: {message}")]
    #[diagnostic(code(fastc::parse))]
    Parse {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("Resolution error: {message}")]
    #[diagnostic(code(fastc::resolve))]
    Resolve {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("Type error: {message}")]
    #[diagnostic(code(fastc::typecheck))]
    Type {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("Safety error: {message}")]
    #[diagnostic(code(fastc::safety))]
    Safety {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("Power of 10 violation [{code}]: {message}")]
    #[diagnostic(code(fastc::p10))]
    P10 {
        code: String,
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("Verification error: {message}")]
    #[diagnostic(code(fastc::verify))]
    Verification {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    /// A program the selected backend can't compile: outside the Pancake
    /// backend's fragment (since 1.6, #234).
    #[error("Backend error: {message}")]
    #[diagnostic(code(fastc::backend))]
    Backend {
        message: String,
        #[label("here")]
        span: Span,
        #[source_code]
        src: String,
        #[help]
        hint: Option<String>,
        /// The file `span` and `src` belong to, when it is not the
        /// file being compiled (a module file, #42). Set by
        /// [`CompileError::relocate`]. Boxed to keep the error small.
        file: Option<Box<String>>,
    },

    #[error("{} errors found", errors.len())]
    #[diagnostic(code(fastc::multiple))]
    Multiple {
        #[related]
        errors: Vec<CompileError>,
    },
}

impl CompileError {
    pub fn parse(message: impl Into<String>, span: Span, src: &str) -> Self {
        let message = message.into();
        let hint = super::fixes::hint_for(super::fixes::Kind::Parse, &message, &span, src);
        CompileError::Parse {
            message,
            span,
            src: src.to_string(),
            hint,
            file: None,
        }
    }

    pub fn parse_with_hint(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Parse {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    pub fn resolve(message: impl Into<String>, span: Span, src: &str) -> Self {
        let message = message.into();
        let hint = super::fixes::hint_for(super::fixes::Kind::Resolve, &message, &span, src);
        CompileError::Resolve {
            message,
            span,
            src: src.to_string(),
            hint,
            file: None,
        }
    }

    pub fn resolve_with_hint(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Resolve {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    pub fn type_error(message: impl Into<String>, span: Span, src: &str) -> Self {
        let message = message.into();
        let hint = super::fixes::hint_for(super::fixes::Kind::Type, &message, &span, src);
        CompileError::Type {
            message,
            span,
            src: src.to_string(),
            hint,
            file: None,
        }
    }

    pub fn type_error_with_hint(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Type {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    pub fn safety(message: impl Into<String>, span: Span, src: &str) -> Self {
        CompileError::Safety {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: None,
            file: None,
        }
    }

    pub fn safety_with_hint(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Safety {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    /// A verification-level failure: an obligation a `V3` build needed
    /// proven was not.
    pub fn verification(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Verification {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    /// A construct the selected backend can't compile.
    pub fn backend(
        message: impl Into<String>,
        span: Span,
        src: &str,
        hint: impl Into<String>,
    ) -> Self {
        CompileError::Backend {
            message: message.into(),
            span,
            src: src.to_string(),
            hint: Some(hint.into()),
            file: None,
        }
    }

    /// Create an error from multiple errors
    /// If there's only one error, returns that error directly
    /// If there are multiple errors, wraps them in a Multiple variant
    pub fn multiple(mut errors: Vec<CompileError>) -> Self {
        match errors.len() {
            0 => panic!("Cannot create error from empty error list"),
            1 => errors.remove(0),
            _ => CompileError::Multiple { errors },
        }
    }
}

impl CompileError {
    /// The source text the error's span points into, if any.
    pub fn source_text(&self) -> Option<&str> {
        match self {
            CompileError::Parse { src, .. }
            | CompileError::Resolve { src, .. }
            | CompileError::Type { src, .. }
            | CompileError::Safety { src, .. }
            | CompileError::P10 { src, .. }
            | CompileError::Verification { src, .. }
            | CompileError::Backend { src, .. } => Some(src.as_str()),
            CompileError::Multiple { .. } => None,
        }
    }

    /// The file the error's span points into, when it is not the file
    /// being compiled (see [`CompileError::relocate`]).
    pub fn file(&self) -> Option<&str> {
        match self {
            CompileError::Parse { file, .. }
            | CompileError::Resolve { file, .. }
            | CompileError::Type { file, .. }
            | CompileError::Safety { file, .. }
            | CompileError::P10 { file, .. }
            | CompileError::Verification { file, .. }
            | CompileError::Backend { file, .. } => file.as_deref().map(String::as_str),
            CompileError::Multiple { .. } => None,
        }
    }

    /// Rename the file of every error: `rename` gets each error's
    /// [`Self::file`] and returns the new one (`None` for the file being
    /// compiled). The language server uses it to show a project's errors
    /// in the module file being edited (#253).
    pub fn map_files(self, rename: &dyn Fn(Option<&str>) -> Option<String>) -> Self {
        match self {
            CompileError::Multiple { errors } => CompileError::Multiple {
                errors: errors.into_iter().map(|e| e.map_files(rename)).collect(),
            },
            mut other => {
                let file = match &mut other {
                    CompileError::Parse { file, .. }
                    | CompileError::Resolve { file, .. }
                    | CompileError::Type { file, .. }
                    | CompileError::Safety { file, .. }
                    | CompileError::P10 { file, .. }
                    | CompileError::Verification { file, .. }
                    | CompileError::Backend { file, .. } => file,
                    CompileError::Multiple { .. } => unreachable!(),
                };
                *file = rename(file.as_deref().map(String::as_str)).map(Box::new);
                other
            }
        }
    }

    /// Point every span that belongs to a module file or the prelude
    /// (see [`super::files`]) at that file: the span becomes relative to
    /// the file, the source text is the file's, and [`Self::file`]
    /// names it (#42). Spans in the entry file are left alone.
    pub fn relocate(self, files: &super::files::SourceFiles) -> Self {
        match self {
            CompileError::Multiple { errors } => CompileError::Multiple {
                errors: errors.into_iter().map(|e| e.relocate(files)).collect(),
            },
            mut other => {
                let (span, src, file) = match &mut other {
                    CompileError::Parse {
                        span, src, file, ..
                    }
                    | CompileError::Resolve {
                        span, src, file, ..
                    }
                    | CompileError::Type {
                        span, src, file, ..
                    }
                    | CompileError::Safety {
                        span, src, file, ..
                    }
                    | CompileError::P10 {
                        span, src, file, ..
                    }
                    | CompileError::Verification {
                        span, src, file, ..
                    }
                    | CompileError::Backend {
                        span, src, file, ..
                    } => (span, src, file),
                    CompileError::Multiple { .. } => unreachable!(),
                };
                if file.is_none()
                    && let Some((f, relative)) = files.relative(span)
                {
                    *span = relative;
                    *src = f.text.clone();
                    *file = Some(Box::new(f.path.clone()));
                } else if file.is_none() && span.end > src.len() {
                    // A module or prelude span ([`super::files::clamp_span`]
                    // keeps them) in a file that is not recorded: no line
                    // to point at, rather than one past the end.
                    *span = 0..0;
                }
                other
            }
        }
    }

    /// Attach a file name for rendering, so the report reads
    /// `╭─[src/main.fc:3:12]` instead of a bare `[3:12]`.
    pub fn with_file_name(self, name: &str) -> NamedError {
        match self {
            CompileError::Multiple { errors } => NamedError {
                inner: CompileError::Multiple { errors: Vec::new() },
                source: None,
                related: errors.into_iter().map(|e| e.with_file_name(name)).collect(),
            },
            other => {
                // A parse error the module loader re-labelled as
                // `in src/foo.fc: ...` carries foo.fc's source text, so
                // name it after that file rather than the entry file.
                let name = match &other {
                    _ if other.file().is_some() => other.file().unwrap_or(name).to_string(),
                    CompileError::Parse { message, .. } => message
                        .strip_prefix("in ")
                        .and_then(|rest| rest.split_once(": "))
                        .map(|(path, _)| path)
                        .filter(|path| path.ends_with(".fc"))
                        .unwrap_or(name)
                        .to_string(),
                    _ => name.to_string(),
                };
                let source = other
                    .source_text()
                    .filter(|s| !s.is_empty())
                    .map(|s| NamedSource::new(name, s.to_string()));
                NamedError {
                    inner: other,
                    source,
                    related: Vec::new(),
                }
            }
        }
    }
}

/// A [`CompileError`] with the name of the file it came from, for
/// terminal rendering. Built by [`CompileError::with_file_name`].
#[derive(Debug)]
pub struct NamedError {
    inner: CompileError,
    source: Option<NamedSource<String>>,
    related: Vec<NamedError>,
}

impl NamedError {
    /// The underlying compile error.
    pub fn inner(&self) -> &CompileError {
        &self.inner
    }
}

impl std::fmt::Display for NamedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.related.is_empty() {
            write!(f, "{}", self.inner)
        } else {
            write!(f, "{} errors found", self.related.len())
        }
    }
}

impl std::error::Error for NamedError {}

impl Diagnostic for NamedError {
    fn code<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        self.inner.code()
    }

    fn help<'a>(&'a self) -> Option<Box<dyn std::fmt::Display + 'a>> {
        self.inner.help()
    }

    fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
        self.inner.labels()
    }

    fn source_code(&self) -> Option<&dyn miette::SourceCode> {
        match &self.source {
            Some(s) => Some(s as &dyn miette::SourceCode),
            None => None,
        }
    }

    fn related<'a>(&'a self) -> Option<Box<dyn Iterator<Item = &'a dyn Diagnostic> + 'a>> {
        if self.related.is_empty() {
            None
        } else {
            Some(Box::new(self.related.iter().map(|e| e as &dyn Diagnostic)))
        }
    }
}
