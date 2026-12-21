//! Scope and symbol table management

use indexmap::IndexMap;

use crate::ast::{PrimitiveType, TypeExpr};
use crate::lexer::Span;

/// A symbol in the symbol table
#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub ty: TypeExpr,
    pub span: Span,
}

/// Kind of symbol
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolKind {
    /// Local or parameter variable
    Variable,
    /// Function. `generic_params` holds the declared type-parameter names
    /// in declaration order; empty for non-generic functions.
    Function {
        is_unsafe: bool,
        generic_params: Vec<String>,
        /// An extern prototype ending in `...` (#181). Only callable
        /// directly: its `TypeExpr::Fn` doesn't record the `...`, so it
        /// can't be used as a function value.
        variadic: bool,
    },
    /// Struct type
    Struct,
    /// Enum type
    Enum,
    /// Constant
    Constant,
    /// Opaque type
    Opaque,
    /// Type parameter introduced by `fn foo[T: Bound1 + Bound2](...)`.
    /// `bounds` lists the trait names this type parameter must satisfy.
    /// Scoped to the function body during resolve/typecheck; erased during
    /// monomorphization.
    TypeParam { bounds: Vec<String> },
    /// Module with its own scope
    Module { scope_id: usize },
}

/// A scope containing symbols
#[derive(Debug, Clone)]
pub struct Scope {
    symbols: IndexMap<String, Symbol>,
    parent: Option<usize>,
}

impl Scope {
    pub fn new(parent: Option<usize>) -> Self {
        Self {
            symbols: IndexMap::new(),
            parent,
        }
    }

    pub fn define(&mut self, symbol: Symbol) -> Result<(), Symbol> {
        if self.symbols.contains_key(&symbol.name) {
            Err(symbol)
        } else {
            self.symbols.insert(symbol.name.clone(), symbol);
            Ok(())
        }
    }

    pub fn lookup_local(&self, name: &str) -> Option<&Symbol> {
        self.symbols.get(name)
    }

    pub fn parent(&self) -> Option<usize> {
        self.parent
    }
}

/// Symbol table with nested scopes
#[derive(Debug, Clone)]
pub struct SymbolTable {
    scopes: Vec<Scope>,
    current: usize,
}

impl SymbolTable {
    pub fn new() -> Self {
        // Start with global scope
        let mut table = Self {
            scopes: vec![Scope::new(None)],
            current: 0,
        };

        // Pre-define builtin types
        table.define_builtins();
        table
    }

    fn define_builtins(&mut self) {
        // Primitive types are handled specially, but we could add builtin functions here
    }

    /// Enter a new scope
    pub fn enter_scope(&mut self) {
        let new_scope = Scope::new(Some(self.current));
        self.scopes.push(new_scope);
        self.current = self.scopes.len() - 1;
    }

    /// Exit the current scope
    pub fn exit_scope(&mut self) {
        if let Some(parent) = self.scopes[self.current].parent() {
            self.current = parent;
        }
    }

    /// Define a symbol in the current scope
    pub fn define(&mut self, symbol: Symbol) -> Result<(), Symbol> {
        self.scopes[self.current].define(symbol)
    }

    /// Lookup a symbol, searching through parent scopes
    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        let mut scope_idx = Some(self.current);

        while let Some(idx) = scope_idx {
            if let Some(sym) = self.scopes[idx].lookup_local(name) {
                return Some(sym);
            }
            scope_idx = self.scopes[idx].parent();
        }

        None
    }

    /// Like [`SymbolTable::lookup`], but also returns the index of the
    /// scope the symbol was found in, so callers can tell which module
    /// a name resolved to.
    pub fn lookup_with_scope(&self, name: &str) -> Option<(usize, &Symbol)> {
        let mut scope_idx = Some(self.current);

        while let Some(idx) = scope_idx {
            if let Some(sym) = self.scopes[idx].lookup_local(name) {
                return Some((idx, sym));
            }
            scope_idx = self.scopes[idx].parent();
        }

        None
    }

    /// Index of the current scope.
    pub fn current_scope(&self) -> usize {
        self.current
    }

    /// Replace a symbol already defined in the current scope (an explicit
    /// `use` overriding a glob-imported name).
    pub fn redefine(&mut self, symbol: Symbol) {
        self.scopes[self.current]
            .symbols
            .insert(symbol.name.clone(), symbol);
    }

    /// Lookup only in the current scope (for redefinition checks)
    pub fn lookup_current(&self, name: &str) -> Option<&Symbol> {
        self.scopes[self.current].lookup_local(name)
    }

    /// Get the current scope depth (for debugging)
    pub fn depth(&self) -> usize {
        let mut depth = 0;
        let mut scope_idx = Some(self.current);
        while let Some(idx) = scope_idx {
            depth += 1;
            scope_idx = self.scopes[idx].parent();
        }
        depth
    }

    /// Enter a new module scope and return its index for storage in the Module symbol
    pub fn enter_module_scope(&mut self) -> usize {
        let new_scope = Scope::new(Some(self.current));
        self.scopes.push(new_scope);
        let scope_id = self.scopes.len() - 1;
        self.current = scope_id;
        scope_id
    }

    /// Look up a name in a specific scope (needed for `use` resolution)
    pub fn lookup_in_scope(&self, scope_id: usize, name: &str) -> Option<&Symbol> {
        self.scopes.get(scope_id)?.lookup_local(name)
    }

    /// Replace the type of `name` defined directly in `scope_id`, if it is
    /// defined there.
    pub fn set_type_in_scope(&mut self, scope_id: usize, name: &str, ty: TypeExpr) {
        if let Some(sym) = self
            .scopes
            .get_mut(scope_id)
            .and_then(|s| s.symbols.get_mut(name))
        {
            sym.ty = ty;
        }
    }

    /// Switch to a specific scope, returning the old scope index (needed for type checker to enter module scopes)
    pub fn set_scope(&mut self, scope_id: usize) -> usize {
        let old = self.current;
        self.current = scope_id;
        old
    }

    /// Get all symbols defined directly in a scope (needed for glob imports)
    pub fn scope_symbols(&self, scope_id: usize) -> Vec<Symbol> {
        if let Some(scope) = self.scopes.get(scope_id) {
            scope.symbols.values().cloned().collect()
        } else {
            Vec::new()
        }
    }

    /// Get all symbol names visible from the current scope (for suggestions)
    pub fn all_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut scope_idx = Some(self.current);

        while let Some(idx) = scope_idx {
            for name in self.scopes[idx].symbols.keys() {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            scope_idx = self.scopes[idx].parent();
        }

        names
    }
}

impl Default for SymbolTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Create a void type for functions that don't return a value
pub fn void_type() -> TypeExpr {
    TypeExpr::Void
}

/// Create a function type from parameters and return type
pub fn fn_type(params: Vec<TypeExpr>, ret: TypeExpr, is_unsafe: bool) -> TypeExpr {
    TypeExpr::Fn {
        is_unsafe,
        params,
        ret: Box::new(ret),
    }
}

/// Get the type for a primitive
pub fn primitive_type(p: PrimitiveType) -> TypeExpr {
    TypeExpr::Primitive(p)
}
