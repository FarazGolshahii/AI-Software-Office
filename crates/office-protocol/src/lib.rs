//! Shared wire types, event schemas and serialization for `office-core`.
//!
//! - Specs: `docs/technical_prd.md` §7; `docs/implementation_plan.md` §4.2 and step P1.1.
//! - Owns the entity types, `ServerEvent` / `ClientCommand`, the versioned envelope,
//!   error codes and the `FloorLayout` types.
//! - Encodes to MessagePack (binary) and JSON (debug). TypeScript types are generated with
//!   `ts-rs` into `apps/desktop-client/src/protocol/generated/` (`cargo xtask gen-ts`).

pub mod blueprint;
pub mod codec;
pub mod commands;
pub mod entities;
pub mod enums;
pub mod envelope;
pub mod error;
pub mod events;
pub mod floor;
pub mod handoff;
#[doc(hidden)]
pub mod samples;

pub use blueprint::*;
pub use commands::*;
pub use entities::*;
pub use enums::*;
pub use envelope::*;
pub use error::*;
pub use events::*;
pub use floor::*;
pub use handoff::*;

/// Wire protocol version spoken by this build.
pub const PROTOCOL_VERSION: u16 = 1;

/// Name and version of this daemon build.
pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Current time in Unix epoch milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// A new prefixed id: `<prefix>_<ulid in lower case>`, e.g. `tsk_01jd…`.
pub fn new_id(prefix: &str) -> String {
    format!(
        "{prefix}_{}",
        ulid::Ulid::generate().to_string().to_lowercase()
    )
}

/// Lower-case, dash-separated slug for branch names (`ai-office/<slug>`).
pub fn slugify(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("project");
    }
    slug.truncate(48);
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_ids() {
        assert_eq!(
            slugify("Task Management SaaS MVP"),
            "task-management-saas-mvp"
        );
        assert_eq!(slugify("  --Hello, World!! "), "hello-world");
        assert_eq!(slugify("???"), "project");
        let id = new_id("tsk");
        assert!(id.starts_with("tsk_") && id.len() == 30, "{id}");
        assert_eq!(task_key(111), "TSK-111");
    }
}
