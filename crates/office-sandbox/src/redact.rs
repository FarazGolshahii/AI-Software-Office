//! Secret redaction (security spec §4.2, plan P1.5): an Aho-Corasick automaton for the exact
//! keys the office knows (provider keys from the keychain) plus a `RegexSet` for secret shapes
//! (`sk-…`, `Bearer …`, PEM private keys, AWS and GitHub tokens, …). Every match becomes
//! `[REDACTED_SECRET]` before text reaches SQLite, the event log or the WebSocket.
//!
//! [`StreamRedactor`] is safe for streams: a secret split across two chunks is still caught,
//! because matches touching the end of the buffer and a short tail are held back until more
//! text (or the end of the stream) arrives.

use aho_corasick::AhoCorasick;
use regex::{Regex, RegexSet};

/// The replacement text (SEC-CMD-03).
pub const REDACTED: &str = "[REDACTED_SECRET]";

/// Bytes held back at the end of a stream chunk so a secret's prefix is never emitted early.
pub const STREAM_TAIL: usize = 128;

// No pattern looks at the text *before* a secret (no leading `\b`): in a stream that text may
// already be emitted, and a left-context test would make streamed and batch redaction differ.
const PATTERNS: &[&str] = &[
    // OpenAI, Anthropic, OpenRouter style keys: sk-…, sk-proj-…, sk-ant-…, sk-or-v1-…
    r"sk-[A-Za-z0-9_\-]{16,}",
    // Bearer tokens in headers or logs.
    r"(?i)bearer\s+[A-Za-z0-9._~+/=\-]{16,}",
    // PEM private keys, through the END line when present.
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
    // AWS access key ids and secret keys in assignments.
    r"(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"(?i)aws_secret_access_key\s*[=:]\s*['\x22]?[A-Za-z0-9/+=]{40}",
    // GitHub tokens.
    r"gh[pousr]_[A-Za-z0-9]{36,}\b",
    r"github_pat_[A-Za-z0-9_]{22,}\b",
    // Slack, Google, Stripe.
    r"xox[abprs]-[A-Za-z0-9\-]{10,}\b",
    r"AIza[0-9A-Za-z_\-]{35}\b",
    r"(?:sk|rk)_live_[0-9A-Za-z]{16,}\b",
    // Generic `api_key = "…"`, `token: …`, `password=…` assignments with key-like values.
    r#"(?i)(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|password)\b\s*[=:]\s*['"]?[A-Za-z0-9_\-/+=.]{16,}"#,
];

/// Finds and masks secrets.
#[derive(Debug, Clone)]
pub struct Redactor {
    literals: Option<AhoCorasick>,
    set: RegexSet,
    regexes: Vec<Regex>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(std::iter::empty::<String>())
    }
}

impl Redactor {
    /// `known` are exact secret values (provider keys); values shorter than 8 characters are
    /// ignored so ordinary words are never masked.
    pub fn new<S: AsRef<str>>(known: impl IntoIterator<Item = S>) -> Self {
        let literals: Vec<String> = known
            .into_iter()
            .map(|s| s.as_ref().trim().to_owned())
            .filter(|s| s.len() >= 8)
            .collect();
        let literals = if literals.is_empty() {
            None
        } else {
            AhoCorasick::new(&literals).ok()
        };
        Self {
            literals,
            set: RegexSet::new(PATTERNS).expect("redaction patterns compile"),
            regexes: PATTERNS
                .iter()
                .map(|p| Regex::new(p).expect("redaction pattern compiles"))
                .collect(),
        }
    }

    /// Byte ranges of every secret in `text`, merged and sorted.
    pub fn find(&self, text: &str) -> Vec<(usize, usize)> {
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        if let Some(ac) = &self.literals {
            ranges.extend(ac.find_iter(text).map(|m| (m.start(), m.end())));
        }
        for index in self.set.matches(text).iter() {
            ranges.extend(
                self.regexes[index]
                    .find_iter(text)
                    .map(|m| (m.start(), m.end())),
            );
        }
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (s, e) in ranges {
            match merged.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        merged
    }

    /// `text` with every secret replaced.
    pub fn redact(&self, text: &str) -> String {
        let ranges = self.find(text);
        if ranges.is_empty() {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (s, e) in ranges {
            out.push_str(&text[at..s]);
            out.push_str(REDACTED);
            at = e;
        }
        out.push_str(&text[at..]);
        out
    }

    pub fn contains_secret(&self, text: &str) -> bool {
        !self.find(text).is_empty()
    }
}

/// Redacts a stream chunk by chunk.
#[derive(Debug, Clone)]
pub struct StreamRedactor {
    redactor: Redactor,
    pending: String,
}

impl StreamRedactor {
    pub fn new(redactor: Redactor) -> Self {
        Self {
            redactor,
            pending: String::new(),
        }
    }

    /// Adds a chunk and returns the text that is safe to emit now.
    pub fn push(&mut self, chunk: &str) -> String {
        self.pending.push_str(chunk);
        let len = self.pending.len();
        let ranges = self.redactor.find(&self.pending);
        // Hold back from the start of a match that touches the end (it may continue)…
        let mut safe = len;
        if let Some(&(s, e)) = ranges.last()
            && e == len
        {
            safe = s;
        }
        // …and always a short tail, which may be the beginning of a secret not yet matched.
        safe = safe.min(len.saturating_sub(STREAM_TAIL));
        while !self.pending.is_char_boundary(safe) {
            safe -= 1;
        }
        // Do not cut through a finished match.
        for &(s, e) in &ranges {
            if s < safe && safe < e {
                safe = s;
            }
        }
        if safe == 0 {
            return String::new();
        }
        let emit: String = self.pending.drain(..safe).collect();
        self.redactor.redact(&emit)
    }

    /// Flushes the rest at the end of the stream.
    pub fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        self.redactor.redact(&rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk-proj-1234567890abcdef1234567890abcdef";

    #[test]
    fn masks_known_shapes() {
        let r = Redactor::default();
        for secret in [
            KEY,
            "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv",
            "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc",
            "AKIAIOSFODNN7EXAMPLE",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----",
            "api_key = \"abcdefghij0123456789\"",
            "xoxb-1234567890-abcdefghij",
        ] {
            let out = r.redact(&format!("before {secret} after"));
            assert!(out.contains(REDACTED), "{secret}: {out}");
            assert!(!out.contains(secret), "{secret}: {out}");
            assert!(
                out.starts_with("before ") && out.ends_with(" after"),
                "{out}"
            );
        }
        // Ordinary code survives.
        let code = "const token = getToken(); let skipped = 3; // sk-short";
        assert_eq!(r.redact(code), code);
    }

    #[test]
    fn literal_keys_from_the_keychain() {
        let r = Redactor::new(["my-provider-key-0001", "short"]);
        assert_eq!(
            r.redact("key=my-provider-key-0001!"),
            format!("key={REDACTED}!")
        );
        assert_eq!(r.redact("short"), "short");
    }

    /// Property test: for many random chunkings, the stream output equals the batch output
    /// and never contains a secret.
    #[test]
    fn streaming_matches_batch_for_any_chunking() {
        let redactor = Redactor::new(["literal-secret-value-42"]);
        let text = format!(
            "line 1 ok\nexport OPENAI_API_KEY={KEY}\nAuthorization: Bearer abcdefghijklmnop0123456789\n\
             -----BEGIN PRIVATE KEY-----\nAAAA\nBBBB\n-----END PRIVATE KEY-----\nliteral-secret-value-42 done\n{}",
            "tail text ".repeat(30)
        );
        let batch = redactor.redact(&text);
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..300 {
            let mut s = StreamRedactor::new(redactor.clone());
            let mut out = String::new();
            let mut rest = text.as_str();
            while !rest.is_empty() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let mut n = 1 + (seed % 40) as usize;
                n = n.min(rest.len());
                while !rest.is_char_boundary(n) {
                    n += 1;
                }
                out.push_str(&s.push(&rest[..n]));
                rest = &rest[n..];
            }
            out.push_str(&s.finish());
            assert_eq!(out, batch);
            assert!(!out.contains(KEY) && !out.contains("literal-secret-value-42"));
        }
    }
}
