//! Module loader for expanding `mod` declarations
//!
//! Recursively loads module files and merges them into a single AST.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::ast::{File, Item, ModDecl};
use crate::diag::CompileError;
use crate::diag::files::{SourceFiles, shift_tokens};
use crate::lexer::{Lexer, strip_comments};
use crate::parser::Parser;

use super::resolver::{ModuleError, ModuleResolver};

/// Module loader that expands `mod name;` declarations
pub struct ModuleLoader {
    /// Module resolver for finding files
    resolver: ModuleResolver,
    /// Tracks loaded files to prevent circular imports
    loaded: HashSet<PathBuf>,
    /// Every module file loaded, with the base offset its spans were
    /// shifted by (#42).
    files: SourceFiles,
    /// Module path of the module being expanded.
    modpath: Vec<String>,
    /// The per-module check this load is for, if any (RFC 0015): module
    /// files it knows unchanged are parsed with their bodies blanked, and
    /// every file loaded is recorded in it.
    session: Option<crate::db::units::Session>,
}

impl ModuleLoader {
    /// Create a new module loader for the given project root
    pub fn new(project_root: &Path) -> Self {
        Self {
            resolver: ModuleResolver::new(project_root.to_path_buf()),
            loaded: HashSet::new(),
            files: SourceFiles::default(),
            modpath: Vec::new(),
            session: None,
        }
    }

    /// Load for a per-module check (RFC 0015): module files the session
    /// knows unchanged are parsed with their function bodies blanked, and
    /// every file loaded is recorded in it.
    pub fn set_session(&mut self, session: Option<crate::db::units::Session>) {
        self.session = session;
    }

    /// Take back the session given to [`Self::set_session`].
    pub fn take_session(&mut self) -> Option<crate::db::units::Session> {
        self.session.take()
    }

    /// Create a new module loader with dependency directories
    pub fn with_dep_dirs(project_root: &Path, dep_dirs: Vec<(String, PathBuf)>) -> Self {
        Self {
            resolver: ModuleResolver::with_dep_dirs(project_root.to_path_buf(), dep_dirs),
            loaded: HashSet::new(),
            files: SourceFiles::default(),
            modpath: Vec::new(),
            session: None,
        }
    }

    /// Create a module loader from a source file path
    ///
    /// Walks up the directory tree to find the project root (fastc.toml)
    pub fn from_source_file(source_path: &Path) -> Option<Self> {
        ModuleResolver::from_source_file(source_path).map(|resolver| Self {
            resolver,
            loaded: HashSet::new(),
            files: SourceFiles::default(),
            modpath: Vec::new(),
            session: None,
        })
    }

    /// Expand all external `mod name;` declarations in an AST
    ///
    /// This modifies the AST in place, replacing external module declarations
    /// with inline modules containing the loaded content.
    pub fn expand_modules(&mut self, ast: &mut File, source_dir: &Path) -> Result<(), LoaderError> {
        let mut new_items = Vec::new();

        for item in std::mem::take(&mut ast.items) {
            match item {
                Item::Mod(mod_decl) if mod_decl.body.is_none() => {
                    // External module - load and expand
                    self.modpath.push(mod_decl.name.clone());
                    let expanded = self.load_and_expand_module(&mod_decl, source_dir);
                    self.modpath.pop();
                    new_items.push(Item::Mod(expanded?));
                }
                Item::Mod(mut mod_decl) if mod_decl.body.is_some() => {
                    // Inline module - recursively expand nested modules
                    if let Some(ref mut body) = mod_decl.body {
                        let mut inner_ast = File {
                            items: std::mem::take(body),
                        };
                        self.modpath.push(mod_decl.name.clone());
                        let expanded = self.expand_modules(&mut inner_ast, source_dir);
                        self.modpath.pop();
                        expanded?;
                        *body = inner_ast.items;
                    }
                    new_items.push(Item::Mod(mod_decl));
                }
                other => new_items.push(other),
            }
        }

        ast.items = new_items;
        Ok(())
    }

    /// Load a module file and expand any nested modules
    fn load_and_expand_module(
        &mut self,
        mod_decl: &ModDecl,
        source_dir: &Path,
    ) -> Result<ModDecl, LoaderError> {
        // Resolve module to file path
        let module_path = self.resolve_module_path(&mod_decl.name, source_dir)?;

        // Check for circular imports
        let canonical = module_path
            .canonicalize()
            .unwrap_or_else(|_| module_path.clone());
        if self.loaded.contains(&canonical) {
            return Err(LoaderError::CircularImport {
                module: mod_decl.name.clone(),
                path: module_path,
            });
        }
        self.loaded.insert(canonical.clone());

        // Load and parse the module file
        let source = match overlay_text(&canonical) {
            Some(text) => Ok(text),
            None => std::fs::read_to_string(&module_path),
        }
        .map_err(|e| LoaderError::Io {
            path: module_path.clone(),
            error: e.to_string(),
        })?;

        let mut ast = self.parse_module(source, &module_path)?;

        // Get the directory of the module for resolving nested modules
        let module_dir = module_path.parent().unwrap_or(source_dir);

        // Recursively expand any nested modules
        self.expand_modules(&mut ast, module_dir)?;

        // Create an inline module with the loaded content
        Ok(ModDecl {
            is_pub: mod_decl.is_pub,
            name: mod_decl.name.clone(),
            body: Some(ast.items),
            span: mod_decl.span.clone(),
            header: mod_decl.header.clone(),
            inline: false,
        })
    }

    /// Resolve a module name to its file path
    fn resolve_module_path(&self, name: &str, source_dir: &Path) -> Result<PathBuf, LoaderError> {
        // First try relative to source directory
        let direct_path = source_dir.join(format!("{}.fc", name));
        if direct_path.exists() {
            return Ok(direct_path);
        }

        // Try directory module
        let dir_path = source_dir.join(name).join("mod.fc");
        if dir_path.exists() {
            return Ok(dir_path);
        }

        // Fall back to resolver (uses src/ directory)
        match self.resolver.find_module_file(name) {
            Ok(path) => Ok(path),
            Err(_) => Err(LoaderError::ModuleNotFound {
                name: name.to_string(),
                searched: vec![direct_path, dir_path],
            }),
        }
    }

    /// Parse a module file into an AST. Its spans are shifted to the
    /// next free base offset and the file is recorded in
    /// [`Self::files`], so later passes can tell which file a span is
    /// in (#42).
    fn parse_module(&mut self, source: String, path: &Path) -> Result<File, LoaderError> {
        let base = self.files.next_module_base();
        if !crate::diag::files::module_fits(base, source.len()) {
            return Err(LoaderError::Parse {
                path: path.to_path_buf(),
                error: "module does not fit in the source span range before the prelude".into(),
                source_error: None,
            });
        }
        let filename = path.to_string_lossy().to_string();
        // A module file a per-module check knows unchanged is parsed with
        // its function bodies blanked (RFC 0015).
        if let Some((info, hash)) = self.session.as_ref().and_then(|s| s.blank_info(&source))
            && let Some(file) = crate::db::memo::get_or(
                // A compiler service keeps the parse (RFC 0015 phase 4).
                format!("blank/{}/{}/{}", hash, filename, base),
                || {
                    let blanked = crate::db::units::blank(&source, &info);
                    parse_at(&blanked, &filename, base).ok().map(|(f, _)| f)
                },
            )
        {
            // In a fresh process the AST has a single owner. A daemon
            // retains its own copy before recursive module expansion.
            let file = std::sync::Arc::unwrap_or_clone(file);
            if let Some(session) = self.session.as_mut() {
                // The tokens and items are read only for a file parsed
                // whole: a blanked one comes with its info.
                session.add_unit(
                    &filename,
                    self.modpath.clone(),
                    base,
                    &source,
                    Some((info, hash)),
                    &[],
                    &file,
                    0,
                );
            }
            self.files.add(base, filename, source);
            return Ok(file);
        }
        let mut tokens = strip_comments(Lexer::new(&source).collect());
        shift_tokens(&mut tokens, base);

        let mut parser = Parser::new(&tokens, &source, &filename).with_base(base);
        let parsed = parser.parse_file();
        let closures = parser.closures();
        if let (Ok(file), Some(session)) = (&parsed, self.session.as_mut()) {
            session.add_unit(
                &filename,
                self.modpath.clone(),
                base,
                &source,
                None,
                &tokens,
                file,
                closures,
            );
        }
        self.files.add(base, filename, source);
        parsed.map_err(|e| {
            let e = e.relocate(&self.files);
            LoaderError::Parse {
                path: path.to_path_buf(),
                error: e.to_string(),
                source_error: Some(Box::new(e)),
            }
        })
    }

    /// The module files loaded so far, with their base offsets.
    pub fn files(&self) -> &SourceFiles {
        &self.files
    }

    /// Take the module files loaded so far.
    pub fn take_files(&mut self) -> SourceFiles {
        std::mem::take(&mut self.files)
    }

    /// Get the project root directory
    pub fn root(&self) -> &Path {
        self.resolver.root()
    }
}

thread_local! {
    /// Module file texts that replace what is on disk, by canonical path
    /// (an editor's unsaved buffers, #253). Set by [`with_overlay`].
    static OVERLAY: std::cell::RefCell<std::collections::HashMap<PathBuf, String>> =
        std::cell::RefCell::default();
}

/// Run `f` with the module loader reading each file of `files` (path to
/// text) from the map instead of the disk: how the language server checks
/// a project with a document's unsaved text (#253).
pub fn with_overlay<R>(
    files: std::collections::HashMap<PathBuf, String>,
    f: impl FnOnce() -> R,
) -> R {
    let canonical = files
        .into_iter()
        .map(|(p, t)| (p.canonicalize().unwrap_or(p), t))
        .collect();
    let prev = OVERLAY.with(|o| std::mem::replace(&mut *o.borrow_mut(), canonical));
    let out = f();
    OVERLAY.with(|o| *o.borrow_mut() = prev);
    out
}

fn overlay_text(canonical: &Path) -> Option<String> {
    OVERLAY.with(|o| o.borrow().get(canonical).cloned())
}

/// Parse `source` (the text of `filename`) at `base`, as the loader
/// parses a module file; also returns the tokens.
pub(crate) fn parse_at(
    source: &str,
    filename: &str,
    base: usize,
) -> Result<(File, Vec<crate::lexer::Spanned<crate::lexer::Token>>), crate::diag::CompileError> {
    let mut tokens = strip_comments(Lexer::new(source).collect());
    shift_tokens(&mut tokens, base);
    let file = Parser::new(&tokens, source, filename)
        .with_base(base)
        .parse_file()?;
    Ok((file, tokens))
}

/// Errors that can occur during module loading
#[derive(Debug)]
pub enum LoaderError {
    /// Module file not found
    ModuleNotFound {
        name: String,
        searched: Vec<PathBuf>,
    },
    /// Circular import detected
    CircularImport { module: String, path: PathBuf },
    /// IO error reading module file
    Io { path: PathBuf, error: String },
    /// Parse error in module file. `source_error` keeps the original
    /// diagnostic (span and source text of the module file) so it can
    /// be rendered against the right file.
    Parse {
        path: PathBuf,
        error: String,
        source_error: Option<Box<CompileError>>,
    },
    /// Module resolution error
    Resolution(ModuleError),
}

impl std::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoaderError::ModuleNotFound { name, searched } => {
                write!(f, "module '{}' not found, searched: ", name)?;
                for (i, path) in searched.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", path.display())?;
                }
                Ok(())
            }
            LoaderError::CircularImport { module, path } => {
                write!(
                    f,
                    "circular import detected: module '{}' at {}",
                    module,
                    path.display()
                )
            }
            LoaderError::Io { path, error } => {
                write!(f, "failed to read {}: {}", path.display(), error)
            }
            LoaderError::Parse { path, error, .. } => {
                write!(f, "failed to parse {}: {}", path.display(), error)
            }
            LoaderError::Resolution(e) => write!(f, "{}", e),
        }
    }
}

impl std::error::Error for LoaderError {}

impl From<ModuleError> for LoaderError {
    fn from(e: ModuleError) -> Self {
        LoaderError::Resolution(e)
    }
}

impl From<LoaderError> for CompileError {
    fn from(e: LoaderError) -> Self {
        match e {
            // Keep the module file's own span and source, and name the
            // file in the message (the report header shows the entry
            // file's name).
            LoaderError::Parse {
                path,
                source_error: Some(inner),
                ..
            } => match *inner {
                CompileError::Parse {
                    message,
                    span,
                    src,
                    hint,
                    ..
                } => CompileError::Parse {
                    message: format!("in {}: {}", path.display(), message),
                    span,
                    src,
                    hint,
                    file: Some(Box::new(path.display().to_string())),
                },
                other => other,
            },
            other => CompileError::parse(other.to_string(), 0..0, ""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn exhausted_module_layout_rejects_even_an_empty_file() {
        let mut loader = ModuleLoader::new(Path::new("."));
        let last = crate::diag::files::PRELUDE_BASE - 4096;
        loader.files.add(last, "last.fc", "");
        let result = loader.parse_module(String::new(), Path::new("extra.fc"));
        assert!(matches!(result, Err(LoaderError::Parse { .. })));
        assert_eq!(loader.files.iter().count(), 1);
    }

    fn setup_test_project() -> TempDir {
        let dir = TempDir::new().unwrap();

        // Create project structure
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("fastc.toml"),
            "[package]\nname = \"test\"\n",
        )
        .unwrap();

        dir
    }

    #[test]
    fn test_expand_simple_module() {
        let project = setup_test_project();

        // Create main file with mod declaration
        fs::write(
            project.path().join("src/main.fc"),
            "mod utils;\nfn main() -> i32 { return 0; }",
        )
        .unwrap();

        // Create utils module
        fs::write(
            project.path().join("src/utils.fc"),
            "fn helper() -> i32 { return 42; }",
        )
        .unwrap();

        // Parse main file
        let source = fs::read_to_string(project.path().join("src/main.fc")).unwrap();
        let lexer = Lexer::new(&source);
        let tokens = strip_comments(lexer.collect());
        let mut parser = Parser::new(&tokens, &source, "src/main.fc");
        let mut ast = parser.parse_file().unwrap();

        // Expand modules
        let mut loader = ModuleLoader::new(project.path());
        loader
            .expand_modules(&mut ast, &project.path().join("src"))
            .unwrap();

        // Check that module was expanded
        assert_eq!(ast.items.len(), 2); // mod utils (now inline) + fn main
        if let Item::Mod(mod_decl) = &ast.items[0] {
            assert_eq!(mod_decl.name, "utils");
            assert!(mod_decl.body.is_some());
            assert_eq!(mod_decl.body.as_ref().unwrap().len(), 1); // fn helper
        } else {
            panic!("expected mod item");
        }
    }

    #[test]
    fn test_circular_import_detection() {
        let project = setup_test_project();

        // Create circular imports: a -> b -> a
        fs::write(project.path().join("src/a.fc"), "mod b;").unwrap();
        fs::write(project.path().join("src/b.fc"), "mod a;").unwrap();

        let source = "mod a;";
        let lexer = Lexer::new(source);
        let tokens = strip_comments(lexer.collect());
        let mut parser = Parser::new(&tokens, source, "main.fc");
        let mut ast = parser.parse_file().unwrap();

        let mut loader = ModuleLoader::new(project.path());
        let result = loader.expand_modules(&mut ast, &project.path().join("src"));

        assert!(matches!(result, Err(LoaderError::CircularImport { .. })));
    }
}
