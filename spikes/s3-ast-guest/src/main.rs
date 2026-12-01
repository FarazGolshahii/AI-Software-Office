//! S3, `tool-ast` hello world: tree-sitter (its C runtime and C grammars) compiled for
//! `wasm32-wasip2` with the WASI SDK, run as a WASI P2 command inside the sandbox host.
//!
//! Guest arguments: `<language> <path>`. Parses the file and lists function-like symbols with a
//! tree-sitter query. Languages: the plan's `tool-ast` set (P1.5).
//! Build: `WASI_SDK_PATH=<sdk> cargo build --release -p s3-ast-guest --target wasm32-wasip2`.

use std::time::Instant;

use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

/// The grammar and a symbol query for a language name.
fn grammar(name: &str) -> Option<(Language, &'static str)> {
    let found: (Language, &'static str) = match name {
        #[cfg(feature = "rust")]
        "rust" => (
            tree_sitter_rust::LANGUAGE.into(),
            "(function_item name: (identifier) @name) (struct_item name: (type_identifier) @name)",
        ),
        #[cfg(feature = "typescript")]
        "typescript" => (
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            "(function_declaration name: (identifier) @name) (interface_declaration name: (type_identifier) @name)",
        ),
        #[cfg(feature = "typescript")]
        "tsx" => (
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            "(function_declaration name: (identifier) @name) (interface_declaration name: (type_identifier) @name)",
        ),
        #[cfg(feature = "javascript")]
        "javascript" => (
            tree_sitter_javascript::LANGUAGE.into(),
            "(function_declaration name: (identifier) @name)",
        ),
        #[cfg(feature = "python")]
        "python" => (
            tree_sitter_python::LANGUAGE.into(),
            "(function_definition name: (identifier) @name) (class_definition name: (identifier) @name)",
        ),
        #[cfg(feature = "go")]
        "go" => (
            tree_sitter_go::LANGUAGE.into(),
            "(function_declaration name: (identifier) @name)",
        ),
        #[cfg(feature = "json")]
        "json" => (
            tree_sitter_json::LANGUAGE.into(),
            "(pair key: (string) @name)",
        ),
        #[cfg(feature = "css")]
        "css" => (
            tree_sitter_css::LANGUAGE.into(),
            "(class_selector (class_name) @name)",
        ),
        #[cfg(feature = "markdown")]
        "markdown" => (
            tree_sitter_md::LANGUAGE.into(),
            "(atx_heading (inline) @name)",
        ),
        _ => return None,
    };
    Some(found)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (lang, path) = (
        args.get(1).map_or("", String::as_str),
        args.get(2).map_or("", String::as_str),
    );
    let Some((language, query_source)) = grammar(lang) else {
        eprintln!("unknown or not compiled-in language {lang:?}");
        std::process::exit(2);
    };
    let source = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            std::process::exit(3);
        }
    };

    let t = Instant::now();
    let mut parser = Parser::new();
    parser.set_language(&language).expect("grammar version");
    let tree = parser.parse(&source, None).expect("parse");
    let parse_ms = t.elapsed().as_secs_f64() * 1e3;

    let t = Instant::now();
    let mut names = Vec::new();
    match Query::new(&language, query_source) {
        Ok(query) => {
            let mut cursor = QueryCursor::new();
            let mut matches = cursor.matches(&query, tree.root_node(), source.as_slice());
            while let Some(m) = matches.next() {
                for capture in m.captures() {
                    names.push(
                        capture
                            .node
                            .utf8_text(&source)
                            .unwrap_or("?")
                            .trim()
                            .to_owned(),
                    );
                }
            }
        }
        Err(e) => eprintln!("query error: {e}"),
    }
    let query_ms = t.elapsed().as_secs_f64() * 1e3;

    let first: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    println!(
        "{lang}: {} bytes, {} nodes, errors {} | parse {parse_ms:.1} ms, query {query_ms:.1} ms | {} symbols, first {first:?}",
        source.len(),
        tree.root_node().descendant_count(),
        tree.root_node().has_error(),
        names.len()
    );
}
