//! The shared library: documents, revisions and "read into context" records.

use office_protocol::{DocReader, DocStatusKind, WikiDoc, WikiGroup, WikiRevision};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::sql::{bool_col, enum_col};
use crate::{DbError, DbResult};

fn row_doc(row: &Row<'_>) -> rusqlite::Result<WikiDoc> {
    Ok(WikiDoc {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        path: row.get("path")?,
        title: row.get("title")?,
        group: enum_col::<WikiGroup>(row, "group_key")?,
        pinned: bool_col(row, "pinned")?,
        status_kind: enum_col::<DocStatusKind>(row, "status_kind")?,
        status_text: row.get("status_text")?,
        owner_agent_id: row.get("owner_agent_id")?,
        current_rev: row.get("current_rev")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_doc(conn: &Connection, d: &WikiDoc) -> DbResult<()> {
    conn.execute(
        "INSERT INTO wiki_docs (id, project_id, path, title, group_key, pinned, status_kind, status_text, owner_agent_id, current_rev, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
         ON CONFLICT(id) DO UPDATE SET path=excluded.path, title=excluded.title, group_key=excluded.group_key,
            pinned=excluded.pinned, status_kind=excluded.status_kind, status_text=excluded.status_text,
            owner_agent_id=excluded.owner_agent_id, current_rev=excluded.current_rev, updated_at=excluded.updated_at",
        params![
            d.id,
            d.project_id,
            d.path,
            d.title,
            d.group.as_str(),
            d.pinned,
            d.status_kind.as_str(),
            d.status_text,
            d.owner_agent_id,
            d.current_rev,
            d.updated_at
        ],
    )?;
    Ok(())
}

pub fn get_doc(conn: &Connection, id: &str) -> DbResult<WikiDoc> {
    conn.query_row("SELECT * FROM wiki_docs WHERE id = ?1", [id], row_doc)
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("document {id}")))
}

pub fn doc_by_path(conn: &Connection, project_id: &str, path: &str) -> DbResult<Option<WikiDoc>> {
    Ok(conn
        .query_row(
            "SELECT * FROM wiki_docs WHERE project_id = ?1 AND path = ?2",
            params![project_id, path],
            row_doc,
        )
        .optional()?)
}

pub fn docs(conn: &Connection, project_id: &str) -> DbResult<Vec<WikiDoc>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM wiki_docs WHERE project_id = ?1 ORDER BY pinned DESC, group_key, path",
    )?;
    let rows = stmt.query_map([project_id], row_doc)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn pinned_docs(conn: &Connection, project_id: &str) -> DbResult<Vec<WikiDoc>> {
    let mut stmt =
        conn.prepare("SELECT * FROM wiki_docs WHERE project_id = ?1 AND pinned = 1 ORDER BY path")?;
    let rows = stmt.query_map([project_id], row_doc)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn row_revision(row: &Row<'_>) -> rusqlite::Result<WikiRevision> {
    Ok(WikiRevision {
        doc_id: row.get("doc_id")?,
        rev_label: row.get("rev_label")?,
        note: row.get("note")?,
        author_id: row.get("author_id")?,
        content_sha: row.get("content_sha")?,
        created_at: row.get("created_at")?,
    })
}

pub fn insert_revision(conn: &Connection, r: &WikiRevision, content: &str) -> DbResult<()> {
    conn.execute(
        "INSERT INTO wiki_revisions (doc_id, rev_label, note, author_id, content_sha, content, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(doc_id, rev_label) DO UPDATE SET note=excluded.note, author_id=excluded.author_id,
            content_sha=excluded.content_sha, content=excluded.content, created_at=excluded.created_at",
        params![
            r.doc_id,
            r.rev_label,
            r.note,
            r.author_id,
            r.content_sha,
            content,
            r.created_at
        ],
    )?;
    Ok(())
}

pub fn revisions(conn: &Connection, doc_id: &str) -> DbResult<Vec<WikiRevision>> {
    let mut stmt = conn.prepare(
        "SELECT doc_id, rev_label, note, author_id, content_sha, created_at FROM wiki_revisions
         WHERE doc_id = ?1 ORDER BY created_at, rev_label",
    )?;
    let rows = stmt.query_map([doc_id], row_revision)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn revision_content(conn: &Connection, doc_id: &str, rev_label: &str) -> DbResult<String> {
    conn.query_row(
        "SELECT content FROM wiki_revisions WHERE doc_id = ?1 AND rev_label = ?2",
        params![doc_id, rev_label],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound(format!("revision {rev_label} of document {doc_id}")))
}

pub fn record_read(
    conn: &Connection,
    doc_id: &str,
    agent_id: &str,
    reason: &str,
    at: i64,
) -> DbResult<()> {
    conn.execute(
        "INSERT INTO doc_reads (doc_id, agent_id, reason, at) VALUES (?1,?2,?3,?4)",
        params![doc_id, agent_id, reason, at],
    )?;
    Ok(())
}

/// "Read into context" for a project's documents: per document the latest read of each agent,
/// for the `per_doc` agents who read it last, newest first and `limit` in all.
pub fn project_readers(
    conn: &Connection,
    project_id: &str,
    per_doc: u32,
    limit: u32,
) -> DbResult<Vec<DocReader>> {
    let mut stmt = conn.prepare(
        "SELECT doc_id, agent_id, reason, at FROM (
             SELECT doc_id, agent_id, reason, at, id,
                    ROW_NUMBER() OVER (PARTITION BY doc_id ORDER BY at DESC, id DESC) AS nth
             FROM (
                 SELECT r.doc_id, r.agent_id, r.reason, r.at, r.id,
                        ROW_NUMBER() OVER (PARTITION BY r.doc_id, r.agent_id ORDER BY r.at DESC, r.id DESC) AS latest
                 FROM doc_reads r JOIN wiki_docs d ON d.id = r.doc_id
                 WHERE d.project_id = ?1
             )
             WHERE latest = 1
         )
         WHERE nth <= ?2
         ORDER BY at DESC, id DESC
         LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![project_id, i64::from(per_doc), i64::from(limit)],
        |r| {
            Ok(DocReader {
                doc_id: r.get(0)?,
                agent_id: r.get(1)?,
                reason: r.get(2)?,
                at: r.get(3)?,
            })
        },
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Recent readers of a document: (agent id, reason, at), newest first.
pub fn readers(
    conn: &Connection,
    doc_id: &str,
    limit: u32,
) -> DbResult<Vec<(String, String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT agent_id, reason, at FROM doc_reads WHERE doc_id = ?1 ORDER BY at DESC, id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![doc_id, i64::from(limit)], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
