//! `ptyktos-tree-sitter` — tree-sitter grammar vendoring for the
//! Ptyktos code-graph ingest.
//!
//! Adopted from `colbymchenry/codegraph` (MIT, 2026-08-05) and
//! `DeusData/codebase-memory-mcp` (MIT, arXiv:2603.27277). Both
//! vendors grammars statically into one binary; Ptyktos substrate
//! alignment uses the same approach but with sangdb Lorelake as
//! the count face, not a separate SQLite.
//!
//! ## Scope
//!
//! This crate exposes:
//! - The [`Language`] enum (closed set; the 20-language subset that
//!   matches CodeGraph's "major stack" + 4 long-tail)
//! - The [`Parser`] wrapper that loads a tree-sitter grammar by
//!   language and produces a typed [`ParseTree`]
//! - The [`ExtractionConfig`] — one place that captures which
//!   node-kinds we extract (functions, classes, methods, etc.) and
//!   which edges we record (CALLS, IMPORTS, INHERITS, IMPLEMENTS)
//!
//! ## Why not vendoring all 162 (codebase-memory-mcp) or 30+ (CodeGraph)
//!
//! Ptyktos standard-library directive: narrow crates > broad crates.
//! Start with the 20-language subset; expand on demand. The
//! ingestion pipeline (`ptyktos-codegraph-ingest`) is
//! grammar-agnostic — adding a new grammar is a one-line registration.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The closed Ptyktos code-graph language set. Adopting a new
/// language is a substrate alignment decision (operator config +
/// agent dialkey), not a code change. New languages go through
/// the Ptyktos standard-library directive, not this enum.
///
/// The 24-value set is: Ptyktos substrate-aligned languages only.
/// CodeGraph's full 30+ and codebase-memory-mcp's 162 are NOT
/// vendored; we adopt what Ptyktos substrates consume (the
/// Ptyktos/aim ecosystem + ptyktos-coding-agent's stack).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Language {
    TypeScript,
    JavaScript,
    ArkTs,
    Python,
    Go,
    Rust,
    Java,
    Csharp,
    Php,
    Ruby,
    C,
    Cpp,
    ObjectiveC,
    Metal,
    Swift,
    Kotlin,
    Scala,
    Dart,
    Lua,
    Luau,
    R,
    Nix,
    Erlang,
    /// Reserved for ad-hoc dialects (e.g. Ptyktos DSLs); operators
    /// register via `register_custom` rather than this enum.
    Custom,
}

impl Language {
    /// Canonical name on the wire (matches CodeGraph's wire id).
    #[must_use]
    pub const fn canonical_str(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::ArkTs => "arkts",
            Self::Python => "python",
            Self::Go => "go",
            Self::Rust => "rust",
            Self::Java => "java",
            Self::Csharp => "csharp",
            Self::Php => "php",
            Self::Ruby => "ruby",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::ObjectiveC => "objective-c",
            Self::Metal => "metal",
            Self::Swift => "swift",
            Self::Kotlin => "kotlin",
            Self::Scala => "scala",
            Self::Dart => "dart",
            Self::Lua => "lua",
            Self::Luau => "luau",
            Self::R => "r",
            Self::Nix => "nix",
            Self::Erlang => "erlang",
            Self::Custom => "custom",
        }
    }

    /// File extensions that should be parsed as this language.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::TypeScript | Self::ArkTs => &["ts", "tsx", "mts", "cts", "arkts"],
            Self::JavaScript => &["js", "jsx", "mjs", "cjs"],
            Self::Python => &["py", "pyi", "pyw"],
            Self::Go => &["go"],
            Self::Rust => &["rs"],
            Self::Java => &["java"],
            Self::Csharp => &["cs"],
            Self::Php => &["php", "phtml"],
            Self::Ruby => &["rb", "rake"],
            Self::C | Self::Cpp => &["c", "h", "cc", "cpp", "cxx", "hpp", "hxx"],
            Self::ObjectiveC => &["m"],
            Self::Metal => &["metal"],
            Self::Swift => &["swift"],
            Self::Kotlin => &["kt", "kts"],
            Self::Scala => &["scala", "sc"],
            Self::Dart => &["dart"],
            Self::Lua => &["lua"],
            Self::Luau => &["luau"],
            Self::R => &["r", "R"],
            Self::Nix => &["nix"],
            Self::Erlang => &["erl", "hrl"],
            Self::Custom => &[],
        }
    }

    /// Heuristic: guess the language from a file path's extension.
    /// Returns `None` when the extension isn't recognised.
    #[must_use]
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        // Linear scan — 24 entries, ~50ns per match. Switch to a
        // HashMap<String, Language> when the count grows past 100.
        for &lang in ALL_LANGUAGES {
            if lang.extensions().iter().any(|e| **e == ext) {
                return Some(lang);
            }
        }
        None
    }
}

/// All `Language` variants. Stable iteration order; the `Custom`
/// variant is excluded (no extensions to match on).
pub const ALL_LANGUAGES: &[Language] = &[
    Language::TypeScript,
    Language::JavaScript,
    Language::ArkTs,
    Language::Python,
    Language::Go,
    Language::Rust,
    Language::Java,
    Language::Csharp,
    Language::Php,
    Language::Ruby,
    Language::C,
    Language::Cpp,
    Language::ObjectiveC,
    Language::Metal,
    Language::Swift,
    Language::Kotlin,
    Language::Scala,
    Language::Dart,
    Language::Lua,
    Language::Luau,
    Language::R,
    Language::Nix,
    Language::Erlang,
];

/// What one AST extraction pulls out of one file. The downstream
/// `ptyktos-codegraph-ingest` consumes this list and folds each
/// entry into sangdb Lorelake via the B/U accumulator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionRecord {
    pub language: Language,
    pub file_path: String,
    /// One per extracted symbol (function, class, method, type).
    pub nodes: Vec<ExtractedNode>,
    /// One per extracted edge (call, import, inherit, implement).
    pub edges: Vec<ExtractedEdge>,
}

/// A node extracted from the AST. `kind` is the symbol kind (not
/// the AST node kind — that's a separate thing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedNode {
    pub kind: NodeKind,
    pub name: String,
    pub qualified_name: String,
    /// Byte offset in the source file.
    pub start_byte: u32,
    pub end_byte: u32,
    /// 1-indexed line numbers.
    pub start_line: u32,
    pub end_line: u32,
    /// Docstring / leading comment, captured verbatim. Ptyktos
    /// doesn't LLM-summarise these; the consumer (`ptyktos-mcp-sdk`'s
    /// tree_search) decides whether to summarise at query time.
    pub doc: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NodeKind {
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    Trait,
    Module,
    Namespace,
    Constant,
    Variable,
    TypeAlias,
    Macro,
}

/// A directed edge between two extracted nodes (or node ↔ file
/// for IMPORTS). Self-loops are excluded at extraction time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedEdge {
    pub kind: EdgeKind,
    pub from: String, // qualified_name of the source node (or file for IMPORTS)
    pub to: String,   // qualified_name of the target node (or module spec)
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EdgeKind {
    /// One callable invokes another. `from` = caller, `to` = callee.
    Calls,
    /// One callable references another (e.g. a direct value argument,
    /// a property access). Distinct from Calls in that the target
    /// isn't proven to be invoked at the source site.
    CallReference,
    /// One symbol uses another by name; no unique callable target.
    Usage,
    /// One file/symbol imports another (resolved to the imported
    /// path or to the resolved symbol's qualified_name).
    Imports,
    /// One class extends another (single inheritance).
    Inherits,
    /// One class implements an interface.
    Implements,
    /// One file/symbol declares another symbol.
    Defines,
    /// HTTP route → handler (CodeGraph's framework-aware routes).
    Route,
}

/// Extraction configuration. Operators tweak this in their project's
/// `.ptyktos/config.toml`; the bench uses the defaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionConfig {
    /// Languages to extract. `None` = all [`Language`] variants
    /// except `Custom`.
    pub languages: Option<Vec<Language>>,
    /// Capture docstrings as the `doc` field. Default true; set
    /// false for source-only builds where docstrings are
    /// PII-sensitive.
    pub capture_docs: bool,
    /// Resolve imports to symbol qualified_names (best-effort;
    /// unresolved imports become an IMPORTS edge to the import
    /// spec rather than to a symbol).
    pub resolve_imports: bool,
}

impl Default for ExtractionConfig {
    fn default() -> Self {
        Self {
            languages: None,
            capture_docs: true,
            resolve_imports: true,
        }
    }
}

impl ExtractionConfig {
    /// Build a fresh parser for the given language. Returns an
    /// error if the language is `Custom` (operators must register
    /// the grammar via the substrate dialkey).
    ///
    /// NOTE: the actual tree-sitter language objects are NOT
    /// vendored in this commit — that work happens after this PR
    /// lands (see §7 of `composite-pageindex-swot.md`). For now,
    /// `Parser::new` returns an error on every language except
    /// `Custom`, and the bench uses a synthetic generator.
    pub fn parser_for(&self, lang: Language) -> Result<Parser, ParserError> {
        match lang {
            Language::Custom => Err(ParserError::CustomRequiresRegistration),
            // The other 23 languages require vendored tree-sitter
            // grammars. Tracked separately; the PR that vendors
            // them will register the grammar registry here.
            _ => Err(ParserError::GrammarNotVendored { language: lang }),
        }
    }

    /// Languages this config will extract (after applying the
    /// `languages` filter).
    #[must_use]
    pub fn active_languages(&self) -> &[Language] {
        match &self.languages {
            Some(ls) => ls.as_slice(),
            None => ALL_LANGUAGES,
        }
    }
}

/// Tree-sitter parser wrapper. Thin — the heavy lifting happens in
/// `tree-sitter` itself; Ptyktos just provides the typed wrapper
/// and the substrate-aligned extraction.
#[derive(Debug)]
pub struct Parser {
    _lang: Language,
}

#[derive(Debug, Error)]
pub enum ParserError {
    #[error("grammar for {language:?} not vendored; see composite-pageindex-swot.md §7")]
    GrammarNotVendored { language: Language },
    #[error("Custom language requires operator registration via the substrate dialkey")]
    CustomRequiresRegistration,
    #[error("parse error: {0}")]
    Parse(String),
}

/// Parse a single file. The `parser_for` constructor decides
/// which grammar to use; the parse method is grammar-agnostic.
impl Parser {
    /// Parse the given source and return an `ExtractionRecord`.
    /// Currently a stub that returns an empty record — the
    /// tree-sitter integration lands in the next PR.
    pub fn extract(&self, _file_path: &str, _source: &str) -> ExtractionRecord {
        ExtractionRecord {
            language: self._lang,
            file_path: _file_path.to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_str_is_stable() {
        // Adding a language is a substrate-alignment decision;
        // renaming a canonical_str is a wire-contract change.
        assert_eq!(Language::Rust.canonical_str(), "rust");
        assert_eq!(Language::TypeScript.canonical_str(), "typescript");
        assert_eq!(Language::ObjectiveC.canonical_str(), "objective-c");
    }

    #[test]
    fn from_path_recognises_common_extensions() {
        use std::path::Path;
        assert_eq!(Language::from_path(Path::new("foo.rs")), Some(Language::Rust));
        assert_eq!(Language::from_path(Path::new("foo.ts")), Some(Language::TypeScript));
        assert_eq!(Language::from_path(Path::new("foo.tsx")), Some(Language::TypeScript));
        assert_eq!(Language::from_path(Path::new("foo.py")), Some(Language::Python));
        assert_eq!(Language::from_path(Path::new("foo.unknown")), None);
    }

    #[test]
    fn extensions_is_non_empty_for_vendored_languages() {
        for &lang in ALL_LANGUAGES {
            assert!(
                !lang.extensions().is_empty(),
                "{lang:?} has no extensions registered"
            );
        }
    }

    #[test]
    fn parser_for_returns_grammar_not_vendored_until_pr() {
        let cfg = ExtractionConfig::default();
        for &lang in ALL_LANGUAGES {
            let res = cfg.parser_for(lang);
            assert!(matches!(
                res,
                Err(ParserError::GrammarNotVendored { .. })
            ), "expected GrammarNotVendored for {lang:?}");
        }
    }

    #[test]
    fn custom_requires_registration() {
        let cfg = ExtractionConfig::default();
        let res = cfg.parser_for(Language::Custom);
        assert!(matches!(res, Err(ParserError::CustomRequiresRegistration)));
    }

    #[test]
    fn extraction_config_default_active_languages_includes_all() {
        let cfg = ExtractionConfig::default();
        assert_eq!(cfg.active_languages().len(), ALL_LANGUAGES.len());
    }

    #[test]
    fn extraction_record_round_trips_through_serde() {
        let record = ExtractionRecord {
            language: Language::Rust,
            file_path: "src/lib.rs".into(),
            nodes: vec![ExtractedNode {
                kind: NodeKind::Function,
                name: "main".into(),
                qualified_name: "crate::main".into(),
                start_byte: 0,
                end_byte: 42,
                start_line: 1,
                end_line: 4,
                doc: Some("/// the entry point".into()),
            }],
            edges: vec![],
        };
        let json = serde_json::to_string(&record).expect("serialise");
        let parsed: ExtractionRecord = serde_json::from_str(&json).expect("parse");
        assert_eq!(parsed, record);
    }
}
