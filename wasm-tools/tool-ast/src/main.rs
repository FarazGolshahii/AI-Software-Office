//! `tool-ast`: tree-sitter symbol extraction and structural search inside Wasmtime.
//!
//! Grammars (plan P1.5): TypeScript and TSX, JavaScript, Rust, Python, Go, JSON, CSS, Markdown.
//! Built with the WASI SDK for tree-sitter's C sources (spike S3). The host gives each call a
//! fuel budget of 150 M + 6,000 per input byte and refuses inputs over 1 MB (ADR-0023).
//!
//! Operations (JSON on stdin):
//! - `{"op":"symbols","path":"/src/a.rs"}`: functions, types, classes, headings, … with lines.
//! - `{"op":"find_symbol","paths":[…],"name":"Board"}`: symbols whose name contains `name`.
//! - `{"op":"search","paths":[…],"query":"(call_expression) @call"}`: a tree-sitter query.
//! - `{"op":"languages"}`.

use std::io::{Read, Write};

use serde::Deserialize;
use serde_json::{Value, json};
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

const MAX_INPUT: usize = 1024 * 1024;
const MAX_TEXT: usize = 200;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Symbols {
        path: String,
        #[serde(default)]
        language: Option<String>,
    },
    FindSymbol {
        paths: Vec<String>,
        name: String,
        #[serde(default = "max_matches")]
        max_matches: usize,
    },
    Search {
        paths: Vec<String>,
        query: String,
        #[serde(default)]
        language: Option<String>,
        #[serde(default = "max_matches")]
        max_matches: usize,
    },
    Languages,
}

fn max_matches() -> usize {
    200
}

/// Language name for a file extension.
fn language_for(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "py" | "pyi" => "python",
        "go" => "go",
        "json" => "json",
        "css" => "css",
        "md" | "markdown" => "markdown",
        _ => return None,
    })
}

/// Grammar and symbol query. Capture names are the symbol kinds.
fn grammar(name: &str) -> Option<(Language, &'static str)> {
    Some(match name {
        "rust" => (
            tree_sitter_rust::LANGUAGE.into(),
            r#"
            (function_item name: (identifier) @function)
            (function_signature_item name: (identifier) @function)
            (struct_item name: (type_identifier) @struct)
            (enum_item name: (type_identifier) @enum)
            (trait_item name: (type_identifier) @interface)
            (type_item name: (type_identifier) @type)
            (const_item name: (identifier) @const)
            (static_item name: (identifier) @const)
            (mod_item name: (identifier) @module)
            (macro_definition name: (identifier) @macro)
            "#,
        ),
        "typescript" | "tsx" => (
            if name == "tsx" {
                tree_sitter_typescript::LANGUAGE_TSX.into()
            } else {
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
            },
            r#"
            (function_declaration name: (identifier) @function)
            (generator_function_declaration name: (identifier) @function)
            (class_declaration name: (type_identifier) @class)
            (abstract_class_declaration name: (type_identifier) @class)
            (interface_declaration name: (type_identifier) @interface)
            (type_alias_declaration name: (type_identifier) @type)
            (enum_declaration name: (identifier) @enum)
            (method_definition name: (property_identifier) @method)
            (lexical_declaration (variable_declarator name: (identifier) @function value: [(arrow_function) (function_expression)]))
            "#,
        ),
        "javascript" => (
            tree_sitter_javascript::LANGUAGE.into(),
            r#"
            (function_declaration name: (identifier) @function)
            (generator_function_declaration name: (identifier) @function)
            (class_declaration name: (identifier) @class)
            (method_definition name: (property_identifier) @method)
            (lexical_declaration (variable_declarator name: (identifier) @function value: [(arrow_function) (function_expression)]))
            "#,
        ),
        "python" => (
            tree_sitter_python::LANGUAGE.into(),
            r#"
            (function_definition name: (identifier) @function)
            (class_definition name: (identifier) @class)
            "#,
        ),
        "go" => (
            tree_sitter_go::LANGUAGE.into(),
            r#"
            (function_declaration name: (identifier) @function)
            (method_declaration name: (field_identifier) @method)
            (type_spec name: (type_identifier) @type)
            "#,
        ),
        "json" => (
            tree_sitter_json::LANGUAGE.into(),
            "(document (object (pair key: (string) @key)))",
        ),
        "css" => (
            tree_sitter_css::LANGUAGE.into(),
            r#"
            (class_selector (class_name) @selector)
            (id_selector (id_name) @selector)
            (declaration (property_name) @property)
            "#,
        ),
        "markdown" => (
            tree_sitter_md::LANGUAGE.into(),
            "(atx_heading (inline) @heading)",
        ),
        _ => return None,
    })
}

fn main() {
    let mut input = String::new();
    let reply = match std::io::stdin().read_to_string(&mut input) {
        Ok(_) => match serde_json::from_str::<Request>(&input) {
            Ok(req) => handle(req),
            Err(e) => fail("bad_request", format!("cannot parse request: {e}")),
        },
        Err(e) => fail("io", e.to_string()),
    };
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(reply.to_string().as_bytes());
    let _ = out.flush();
}

fn fail(kind: &str, error: impl Into<String>) -> Value {
    json!({ "ok": false, "kind": kind, "error": error.into() })
}

struct Parsed {
    language: &'static str,
    grammar: Language,
    symbol_query: &'static str,
    source: Vec<u8>,
    tree: tree_sitter::Tree,
}

fn parse(path: &str, language: Option<&str>) -> Result<Parsed, Value> {
    let lang = match language {
        Some(l) => grammar(l).map(|_| match l {
            "rust" => "rust",
            "typescript" => "typescript",
            "tsx" => "tsx",
            "javascript" => "javascript",
            "python" => "python",
            "go" => "go",
            "json" => "json",
            "css" => "css",
            _ => "markdown",
        }),
        None => language_for(path),
    }
    .ok_or_else(|| fail("unsupported", format!("no grammar for {path}")))?;
    let (grammar, symbol_query) = grammar(lang).expect("language checked");
    let source = std::fs::read(path).map_err(|e| {
        fail(
            if e.kind() == std::io::ErrorKind::NotFound { "not_found" } else { "io" },
            format!("{path}: {e}"),
        )
    })?;
    if source.len() > MAX_INPUT {
        return Err(fail(
            "too_large",
            format!("{path} is {} bytes; files over 1 MB are not parsed", source.len()),
        ));
    }
    let mut parser = Parser::new();
    parser
        .set_language(&grammar)
        .map_err(|e| fail("grammar", e.to_string()))?;
    let tree = parser
        .parse(&source, None)
        .ok_or_else(|| fail("parse", format!("could not parse {path}")))?;
    Ok(Parsed {
        language: lang,
        grammar,
        symbol_query,
        source,
        tree,
    })
}

fn clip(text: &str) -> String {
    let t = text.trim();
    if t.len() <= MAX_TEXT {
        return t.to_owned();
    }
    let mut cut = MAX_TEXT;
    while !t.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &t[..cut])
}

fn run_query(p: &Parsed, query_source: &str, path: &str, max: usize, out: &mut Vec<Value>) -> Result<(), Value> {
    let query = Query::new(&p.grammar, query_source)
        .map_err(|e| fail("bad_query", format!("query error: {e}")))?;
    let names = query.capture_names();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, p.tree.root_node(), p.source.as_slice());
    while let Some(m) = matches.next() {
        for capture in m.captures() {
            if out.len() >= max {
                return Ok(());
            }
            let node = capture.node;
            let text = node.utf8_text(&p.source).unwrap_or("");
            let text = text.trim_matches('"');
            out.push(json!({
                "path": path,
                "kind": names[capture.index as usize],
                "name": clip(text),
                "line": node.start_position().row + 1,
                "end_line": node.end_position().row + 1,
            }));
        }
    }
    Ok(())
}

fn handle(req: Request) -> Value {
    match req {
        Request::Languages => json!({
            "ok": true,
            "languages": ["typescript", "tsx", "javascript", "rust", "python", "go", "json", "css", "markdown"],
        }),
        Request::Symbols { path, language } => match parse(&path, language.as_deref()) {
            Ok(p) => {
                let mut symbols = Vec::new();
                if let Err(e) = run_query(&p, p.symbol_query, &path, 5_000, &mut symbols) {
                    return e;
                }
                symbols.sort_by_key(|s| s["line"].as_u64().unwrap_or(0));
                json!({
                    "ok": true, "path": path, "language": p.language,
                    "has_errors": p.tree.root_node().has_error(), "symbols": symbols,
                })
            }
            Err(e) => e,
        },
        Request::FindSymbol {
            paths,
            name,
            max_matches,
        } => {
            let needle = name.to_lowercase();
            let mut found = Vec::new();
            let mut skipped = Vec::new();
            for path in &paths {
                match parse(path, None) {
                    Ok(p) => {
                        let mut symbols = Vec::new();
                        if run_query(&p, p.symbol_query, path, 5_000, &mut symbols).is_ok() {
                            found.extend(symbols.into_iter().filter(|s| {
                                s["name"].as_str().is_some_and(|n| n.to_lowercase().contains(&needle))
                            }));
                        }
                    }
                    Err(_) => skipped.push(path.clone()),
                }
                if found.len() >= max_matches {
                    found.truncate(max_matches);
                    break;
                }
            }
            json!({ "ok": true, "matches": found, "skipped": skipped })
        }
        Request::Search {
            paths,
            query,
            language,
            max_matches,
        } => {
            let mut found = Vec::new();
            let mut skipped = Vec::new();
            for path in &paths {
                match parse(path, language.as_deref()) {
                    Ok(p) => {
                        if let Err(e) = run_query(&p, &query, path, max_matches, &mut found)
                            && paths.len() == 1
                        {
                            return e;
                        }
                    }
                    Err(_) => skipped.push(path.clone()),
                }
                if found.len() >= max_matches {
                    break;
                }
            }
            json!({ "ok": true, "matches": found, "skipped": skipped })
        }
    }
}
