//! `cargo xtask extract-icons`
//!
//! Generates `apps/desktop-client/src/design/icons.ts` from `design/DS-Icons.dc.html`.
//! The artboard builds its icon paths inside a script. This module reads that script as
//! data (single-quoted strings, `+`, the `C(cx, cy, r)` circle helper, the `FRAME`
//! constant and `true`) and never executes it.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const SOURCE: &str = "design/DS-Icons.dc.html";
const OUTPUT: &str = "apps/desktop-client/src/design/icons.ts";
const EXPECTED_ICONS: usize = 40;
const EXPECTED_ROLES: usize = 12;
const DEFAULT_INK: &str = "#17181C";

#[derive(Debug, Clone)]
enum Value {
    Str(String),
    Bool(bool),
}

pub fn extract(root: &Path) -> Result<(), String> {
    let source = root.join(SOURCE);
    let text = fs::read_to_string(&source)
        .map_err(|e| format!("cannot read {}: {e}", source.display()))?;

    let frame = string_const(&text, "FRAME")?;
    let icons = parse_rows(array_after(&text, "const I = [")?, &frame)?;
    let roles = parse_rows(array_after(&text, "const R = [")?, &frame)?;
    if icons.len() != EXPECTED_ICONS {
        return Err(format!(
            "expected {EXPECTED_ICONS} interface icons, found {}",
            icons.len()
        ));
    }
    if roles.len() != EXPECTED_ROLES {
        return Err(format!(
            "expected {EXPECTED_ROLES} role glyphs, found {}",
            roles.len()
        ));
    }

    let ts = render(&icons, &roles)?;
    let output = root.join(OUTPUT);
    if let Some(dir) = output.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    fs::write(&output, ts).map_err(|e| format!("cannot write {}: {e}", output.display()))?;
    println!(
        "wrote {OUTPUT}: {} icons, {} role glyphs",
        icons.len(),
        roles.len()
    );
    Ok(())
}

/// The single-quoted literal assigned by `const NAME = '...'`.
fn string_const(text: &str, name: &str) -> Result<String, String> {
    let marker = format!("const {name} = ");
    let start = text
        .find(&marker)
        .ok_or_else(|| format!("`{marker}` not found in {SOURCE}"))?
        + marker.len();
    Parser::new(&text[start..]).string()
}

/// The `[ ... ]` literal that starts at the end of `marker`, brackets balanced, strings respected.
fn array_after<'a>(text: &'a str, marker: &str) -> Result<&'a str, String> {
    let open = text
        .find(marker)
        .ok_or_else(|| format!("`{marker}` not found in {SOURCE}"))?
        + marker.len()
        - 1;
    let bytes = text.as_bytes();
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for (offset, &b) in bytes[open..].iter().enumerate() {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'\'' => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'\'' => in_string = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(&text[open..=open + offset]);
                }
            }
            _ => {}
        }
    }
    Err(format!("unbalanced array after `{marker}`"))
}

/// `[[expr, expr, ...], ...]` into rows of values.
fn parse_rows(block: &str, frame: &str) -> Result<Vec<Vec<Value>>, String> {
    let mut p = Parser::new(block);
    p.expect(b'[')?;
    let mut rows = Vec::new();
    loop {
        if p.eat(b']') {
            break;
        }
        p.expect(b'[')?;
        let mut row = Vec::new();
        loop {
            row.push(p.expr(frame)?);
            if !p.eat(b',') {
                p.expect(b']')?;
                break;
            }
        }
        rows.push(row);
        if !p.eat(b',') {
            p.expect(b']')?;
            break;
        }
    }
    Ok(rows)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            s: text.as_bytes(),
            i: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!(
                "expected `{}` at byte {} of the parsed block",
                c as char, self.i
            ))
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'\'')?;
        let mut out = Vec::new();
        while let Some(&b) = self.s.get(self.i) {
            self.i += 1;
            match b {
                b'\\' => {
                    let next = *self.s.get(self.i).ok_or("dangling escape")?;
                    self.i += 1;
                    out.push(next);
                }
                b'\'' => return String::from_utf8(out).map_err(|e| e.to_string()),
                _ => out.push(b),
            }
        }
        Err("unterminated string".into())
    }

    fn number(&mut self) -> Result<f64, String> {
        self.skip_ws();
        let start = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'.' | b'0'..=b'9') {
            self.i += 1;
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).map_err(|e| e.to_string())?;
        text.parse()
            .map_err(|e| format!("bad number `{text}`: {e}"))
    }

    fn ident(&mut self) -> String {
        self.skip_ws();
        let start = self.i;
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
    }

    fn term(&mut self, frame: &str) -> Result<Value, String> {
        if self.peek() == Some(b'\'') {
            return self.string().map(Value::Str);
        }
        match self.ident().as_str() {
            "FRAME" => Ok(Value::Str(frame.to_owned())),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "C" => {
                self.expect(b'(')?;
                let cx = self.number()?;
                self.expect(b',')?;
                let cy = self.number()?;
                self.expect(b',')?;
                let r = self.number()?;
                self.expect(b')')?;
                Ok(Value::Str(circle(cx, cy, r)))
            }
            other => Err(format!("unsupported token `{other}` at byte {}", self.i)),
        }
    }

    fn expr(&mut self, frame: &str) -> Result<Value, String> {
        let mut value = self.term(frame)?;
        while self.eat(b'+') {
            let rhs = self.term(frame)?;
            value = match (value, rhs) {
                (Value::Str(a), Value::Str(b)) => Value::Str(a + &b),
                _ => return Err("`+` is only supported between strings".into()),
            };
        }
        Ok(value)
    }
}

/// Port of the artboard's helper:
/// `C = (cx, cy, r) => 'M' + (cx - r) + ' ' + cy + 'a' + r + ' ' + r + ' 0 1 0 ' + (2 * r) + ' 0a' + r + ' ' + r + ' 0 1 0 ' + (-2 * r) + ' 0'`.
/// Rust's `Display` for `f64` prints the shortest round-trip form, the same digits as JavaScript.
fn circle(cx: f64, cy: f64, r: f64) -> String {
    format!(
        "M{} {}a{} {} 0 1 0 {} 0a{} {} 0 1 0 {} 0",
        cx - r,
        cy,
        r,
        r,
        2.0 * r,
        r,
        r,
        -2.0 * r
    )
}

fn as_str(row: &[Value], index: usize) -> Result<&str, String> {
    match row.get(index) {
        Some(Value::Str(s)) => Ok(s),
        other => Err(format!(
            "expected a string at position {index}, found {other:?}"
        )),
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn render(icons: &[Vec<Value>], roles: &[Vec<Value>]) -> Result<String, String> {
    let mut ts = String::new();
    ts.push_str(
        "// Generated by `cargo xtask extract-icons` from design/DS-Icons.dc.html. Do not edit by hand.\n\
         // Interface icons: 24 px grid, 1.75 px stroke (2.0 at 16 px), round caps and joins, outline only\n\
         // except `play`. Role glyphs sit on their avatar tint.\n\n\
         export interface IconDef {\n  /** SVG path data on a 24 x 24 viewBox. */\n  readonly d: string;\n  \
         /** Filled instead of stroked. */\n  readonly filled: boolean;\n}\n\n\
         export const ICONS = {\n",
    );
    for row in icons {
        let filled = matches!(row.get(2), Some(Value::Bool(true)));
        let _ = writeln!(
            ts,
            "  {}: {{ d: {}, filled: {filled} }},",
            quote(as_str(row, 0)?),
            quote(as_str(row, 1)?)
        );
    }
    ts.push_str(
        "} as const satisfies Record<string, IconDef>;\n\n\
         export type IconName = keyof typeof ICONS;\n\n\
         export interface RoleGlyph {\n  readonly name: string;\n  \
         /** Avatar tint behind the glyph: identity, not state. */\n  readonly tint: string;\n  \
         /** Stroke colour of the glyph on its tint. */\n  readonly ink: string;\n  readonly d: string;\n}\n\n\
         export const ROLE_GLYPHS = {\n",
    );
    for row in roles {
        let ink = match row.get(4) {
            Some(Value::Str(s)) => s.as_str(),
            _ => DEFAULT_INK,
        };
        let _ = writeln!(
            ts,
            "  {}: {{ name: {}, tint: {}, ink: {}, d: {} }},",
            quote(as_str(row, 1)?),
            quote(as_str(row, 0)?),
            quote(as_str(row, 2)?),
            quote(ink),
            quote(as_str(row, 3)?)
        );
    }
    ts.push_str("} as const satisfies Record<string, RoleGlyph>;\n\nexport type RoleKey = keyof typeof ROLE_GLYPHS;\n");
    Ok(ts)
}
