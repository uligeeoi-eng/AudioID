//! Track queries. `WHERE` fragments are built only from fixed SQL text; user values are always
//! bound parameters, and sort columns come from an allow-list (02 §12).

use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, Connection, Row};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::db::{for_chunks, placeholders};
use crate::error::{ApiError, ErrorCode, Result};
use crate::names::{escape_like, name_norm};
use crate::params::ALGO_VERSION;

pub const STATUSES: [&str; 7] = [
    "new",
    "queued",
    "compiling",
    "compiled",
    "failed",
    "outdated",
    "duplicate",
];

/// `warn_flags` bits (00 §7.2). Bits 4 (CLIPPED) and 8 (LOW_ENERGY) are reserved: nothing sets
/// them, but they stay in the contract.
pub mod flags {
    pub const DUP_SUSPECT: i64 = 1;
    pub const PARTIAL_DECODE: i64 = 2;
    pub const ACOUSTIC_DUP: i64 = 16;
}

/// Index-eligible tracks (00 §7.2): current algorithm, has a fingerprint, not an exact duplicate.
/// The status does not matter. (The blob itself is validated when the index is built.)
pub fn indexable_sql() -> String {
    format!("(algo_version = {ALGO_VERSION} AND fp_bytes IS NOT NULL AND dup_of IS NULL)")
}

/// `ids`/`all_matching` filter shared by `library.list`, `library.stats` and selections.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Filter {
    pub q: Option<String>,
    pub statuses: Option<Vec<String>>,
    pub dup_only: Option<bool>,
    pub collection_id: Option<i64>,
}

impl Filter {
    /// `(" WHERE …" or "", params)`.
    pub fn sql(&self) -> Result<(String, Vec<Sql>)> {
        let mut conds: Vec<String> = Vec::new();
        let mut args: Vec<Sql> = Vec::new();
        if let Some(q) = self.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            conds.push("name_norm LIKE '%' || ? || '%' ESCAPE '\\'".into());
            args.push(Sql::Text(escape_like(&name_norm(q))));
        }
        if let Some(st) = &self.statuses {
            if st.iter().any(|s| !STATUSES.contains(&s.as_str())) {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "unknown status in filter",
                ));
            }
            if !st.is_empty() {
                conds.push(format!("status IN ({})", placeholders(st.len())));
                args.extend(st.iter().map(|s| Sql::Text(s.clone())));
            }
        }
        if self.dup_only == Some(true) {
            conds.push(
                "(dup_of IS NOT NULL OR dup_group IS NOT NULL OR (warn_flags & 1) != 0)".into(),
            );
        }
        if let Some(cid) = self.collection_id {
            conds.push("EXISTS (SELECT 1 FROM collection_tracks ct WHERE ct.collection_id = ? AND ct.track_id = tracks.id)".into());
            args.push(Sql::Integer(cid));
        }
        let sql = if conds.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", conds.join(" AND "))
        };
        Ok((sql, args))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub ids: Option<Vec<i64>>,
    pub all_matching: Option<Filter>,
    pub except_ids: Option<Vec<i64>>,
}

/// Resolves a selection to ascending-unique track ids.
pub fn resolve_selection(conn: &Connection, sel: &Selection) -> Result<Vec<i64>> {
    let mut ids = match (&sel.ids, &sel.all_matching) {
        (Some(ids), None) => {
            if sel.except_ids.is_some() {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "except_ids needs all_matching",
                ));
            }
            ids.clone()
        }
        (None, Some(f)) => {
            let (w, args) = f.sql()?;
            let mut st = conn.prepare(&format!("SELECT id FROM tracks{w} ORDER BY id"))?;
            let rows = st.query_map(params_from_iter(args), |r| r.get::<_, i64>(0))?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            if let Some(ex) = &sel.except_ids {
                v.retain(|id| !ex.contains(id));
            }
            v
        }
        _ => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "selection needs exactly one of ids / all_matching",
            ))
        }
    };
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

pub const TRACK_COLS: &str =
    "id, display_name, size_bytes, duration_ms, duration_exact, status, outdated_reason, \
     error_code, compiled_at_ms, added_at_ms, source_ok, dup_of, dup_group, warn_flags";

/// `TrackRow` of 00 §8.2 from a row selected with [`TRACK_COLS`].
pub fn track_json(r: &Row) -> rusqlite::Result<Value> {
    let id: i64 = r.get(0)?;
    let dup_of: Option<i64> = r.get(11)?;
    let dup_group: Option<i64> = r.get(12)?;
    let warn: i64 = r.get(13)?;
    let (kind, of_id) = if dup_of.is_some() {
        (json!("exact"), json!(dup_of))
    } else if dup_group.is_some() || warn & flags::ACOUSTIC_DUP != 0 {
        (json!("acoustic"), json!(dup_group.filter(|g| *g != id)))
    } else if warn & flags::DUP_SUSPECT != 0 {
        (json!("suspect"), Value::Null)
    } else {
        (Value::Null, Value::Null)
    };
    Ok(json!({
        "id": id,
        "name": r.get::<_, String>(1)?,
        "size": r.get::<_, i64>(2)?,
        "duration_ms": r.get::<_, Option<i64>>(3)?,
        "duration_exact": r.get::<_, i64>(4)? != 0,
        "status": r.get::<_, String>(5)?,
        "outdated_reason": r.get::<_, Option<String>>(6)?,
        "error_code": r.get::<_, Option<String>>(7)?,
        "compiled_at_ms": r.get::<_, Option<i64>>(8)?,
        "added_at_ms": r.get::<_, i64>(9)?,
        "source_ok": r.get::<_, i64>(10)? != 0,
        "dup": { "kind": kind, "of_id": of_id },
        "warn_flags": warn,
    }))
}

fn sort_column(key: &str) -> Result<&'static str> {
    Ok(match key {
        "name" => "name_sort",
        "duration" => "duration_ms",
        "size" => "size_bytes",
        "status" => "status",
        "compiled_at" => "compiled_at_ms",
        "added_at" => "added_at_ms",
        _ => return Err(ApiError::new(ErrorCode::BadRequest, "unknown sort key")),
    })
}

/// `library.list`: `(total, rows)`.
pub fn list(
    conn: &Connection,
    f: &Filter,
    key: &str,
    desc: bool,
    offset: i64,
    limit: i64,
) -> Result<(i64, Vec<Value>)> {
    let col = sort_column(key)?;
    let dir = if desc { "DESC" } else { "ASC" };
    let (w, args) = f.sql()?;
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM tracks{w}"),
        params_from_iter(args.clone()),
        |r| r.get(0),
    )?;
    let sql = format!(
        "SELECT {TRACK_COLS} FROM tracks{w} ORDER BY {col} {dir}, id {dir} LIMIT ? OFFSET ?"
    );
    let mut all = args;
    all.push(Sql::Integer(limit));
    all.push(Sql::Integer(offset));
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(all), track_json)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok((total, out))
}

/// `library.stats` without the `index` part (that one comes from the index manager).
pub fn stats(conn: &Connection, collection_id: Option<i64>) -> Result<Map<String, Value>> {
    let filter = Filter {
        collection_id,
        ..Filter::default()
    };
    let (w, args) = filter.sql()?;
    let and = if w.is_empty() { " WHERE " } else { " AND " };

    let mut by_status = Map::new();
    for s in STATUSES {
        by_status.insert(s.to_string(), json!(0));
    }
    let (mut total, mut dur, mut size) = (0i64, 0i64, 0i64);
    {
        let mut st = conn.prepare(&format!(
            "SELECT status, COUNT(*), COALESCE(SUM(duration_ms),0), COALESCE(SUM(size_bytes),0) FROM tracks{w} GROUP BY status"
        ))?;
        let rows = st.query_map(params_from_iter(args.clone()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for r in rows {
            let (status, n, d, s) = r?;
            by_status.insert(status, json!(n));
            total += n;
            dur += d;
            size += s;
        }
    }
    let count = |extra: &str| -> Result<i64> {
        Ok(conn.query_row(
            &format!("SELECT COUNT(*) FROM tracks{w}{and}{extra}"),
            params_from_iter(args.clone()),
            |r| r.get(0),
        )?)
    };
    let mut out = Map::new();
    out.insert("total".into(), json!(total));
    out.insert("by_status".into(), Value::Object(by_status));
    out.insert("total_duration_ms".into(), json!(dur));
    out.insert("total_size_bytes".into(), json!(size));
    out.insert(
        "outdated_count".into(),
        json!(count("status = 'outdated'")?),
    );
    out.insert(
        "dup_count".into(),
        json!(count(
            "(dup_of IS NOT NULL OR dup_group IS NOT NULL OR (warn_flags & 1) != 0)"
        )?),
    );
    out.insert("indexable_count".into(), json!(count(&indexable_sql())?));
    Ok(out)
}

/// Status a track returns to when it leaves the queue (00 §9.1): derived, there is no column.
pub const PREVIOUS_STATUS_SQL: &str = "CASE WHEN outdated_reason IS NOT NULL THEN 'outdated' \
     WHEN error_code IS NOT NULL THEN 'failed' WHEN fp_bytes IS NOT NULL THEN 'compiled' ELSE 'new' END";

/// Puts `ids` (queued/compiling) back to their derived previous status and clears `queue_pos`.
pub fn restore_previous_status(conn: &Connection, ids: &[i64]) -> Result<usize> {
    let done = for_chunks(ids, |chunk| {
        Ok(conn.execute(
            &format!(
                "UPDATE tracks SET status = {PREVIOUS_STATUS_SQL}, queue_pos = NULL \
                 WHERE status IN ('queued','compiling') AND id IN ({})",
                placeholders(chunk.len())
            ),
            params_from_iter(chunk.iter()),
        )?)
    })?;
    Ok(done.into_iter().sum())
}

#[cfg(test)]
pub(crate) fn insert_test_track(conn: &Connection, name: &str, status: &str, size: i64) -> i64 {
    use crate::names::name_sort;
    conn.execute(
        "INSERT INTO tracks(uri,uri_kind,display_name,name_norm,name_sort,size_bytes,status,added_at_ms) \
         VALUES (?1,'saf_doc',?2,?3,?4,?5,?6,0)",
        rusqlite::params![format!("content://{name}-{size}"), name, name_norm(name), name_sort(name), size, status],
    )
    .unwrap();
    conn.last_insert_rowid()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;

    fn seed(conn: &Connection) -> Vec<i64> {
        vec![
            insert_test_track(conn, "Привіт.mp3", "new", 10),
            insert_test_track(conn, "Track_2.mp3", "compiled", 20),
            insert_test_track(conn, "Track_10.mp3", "failed", 30),
            insert_test_track(conn, "100%_real.mp3", "queued", 40),
        ]
    }

    #[test]
    fn unicode_search_goes_through_name_norm() {
        let (_d, db) = test_db();
        db.write(|c| {
            seed(c);
            let f = Filter {
                q: Some("ПРИВІТ".into()),
                ..Filter::default()
            };
            let (total, rows) = list(c, &f, "name", false, 0, 50)?;
            assert_eq!((total, rows.len()), (1, 1));
            assert_eq!(rows[0]["name"], "Привіт.mp3");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn like_wildcards_are_literal() {
        let (_d, db) = test_db();
        db.write(|c| {
            seed(c);
            let f = Filter {
                q: Some("100%_".into()),
                ..Filter::default()
            };
            assert_eq!(list(c, &f, "name", false, 0, 50)?.0, 1);
            let f = Filter {
                q: Some("%".into()),
                ..Filter::default()
            };
            assert_eq!(
                list(c, &f, "name", false, 0, 50)?.0,
                1,
                "a lone % must not match everything"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn natural_sort_and_tie_break() {
        let (_d, db) = test_db();
        db.write(|c| {
            seed(c);
            let (_, rows) = list(c, &Filter::default(), "name", false, 0, 50)?;
            let names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
            let p2 = names.iter().position(|n| *n == "Track_2.mp3").unwrap();
            let p10 = names.iter().position(|n| *n == "Track_10.mp3").unwrap();
            assert!(p2 < p10);
            let (_, desc) = list(c, &Filter::default(), "size", true, 0, 2)?;
            assert_eq!(desc[0]["size"], 40);
            assert_eq!(
                list(c, &Filter::default(), "size", true, 2, 50)?.1.len(),
                2,
                "offset works"
            );
            assert!(list(
                c,
                &Filter::default(),
                "name; DROP TABLE tracks",
                false,
                0,
                1
            )
            .is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn status_filter_is_validated() {
        let (_d, db) = test_db();
        db.write(|c| {
            seed(c);
            let f = Filter {
                statuses: Some(vec!["compiled".into(), "failed".into()]),
                ..Filter::default()
            };
            assert_eq!(list(c, &f, "name", false, 0, 50)?.0, 2);
            let bad = Filter {
                statuses: Some(vec!["x' OR '1'='1".into()]),
                ..Filter::default()
            };
            assert!(list(c, &bad, "name", false, 0, 50).is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn selection_resolves_ids_and_all_matching_minus_except() {
        let (_d, db) = test_db();
        db.write(|c| {
            let ids = seed(c);
            let by_ids = Selection {
                ids: Some(vec![ids[2], ids[0], ids[2]]),
                all_matching: None,
                except_ids: None,
            };
            assert_eq!(resolve_selection(c, &by_ids)?, vec![ids[0], ids[2]]);
            let all = Selection {
                ids: None,
                all_matching: Some(Filter {
                    statuses: Some(vec!["new".into(), "compiled".into(), "failed".into()]),
                    ..Filter::default()
                }),
                except_ids: Some(vec![ids[1]]),
            };
            assert_eq!(resolve_selection(c, &all)?, vec![ids[0], ids[2]]);
            let both = Selection {
                ids: Some(vec![]),
                all_matching: Some(Filter::default()),
                except_ids: None,
            };
            assert!(resolve_selection(c, &both).is_err());
            let neither = Selection {
                ids: None,
                all_matching: None,
                except_ids: None,
            };
            assert!(resolve_selection(c, &neither).is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn stats_count_by_status() {
        let (_d, db) = test_db();
        db.write(|c| {
            seed(c);
            let s = stats(c, None)?;
            assert_eq!(s["total"], 4);
            assert_eq!(s["by_status"]["compiled"], 1);
            assert_eq!(s["by_status"]["duplicate"], 0);
            assert_eq!(s["total_size_bytes"], 100);
            assert_eq!(s["indexable_count"], 0);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn previous_status_is_derived_not_stored() {
        let (_d, db) = test_db();
        db.write(|c| {
            let a = insert_test_track(c, "a", "queued", 1);
            let b = insert_test_track(c, "b", "queued", 2);
            let d = insert_test_track(c, "d", "compiling", 3);
            let e = insert_test_track(c, "e", "queued", 4);
            c.execute(
                "UPDATE tracks SET outdated_reason='file_changed', fp_bytes=5 WHERE id=?1",
                [a],
            )?;
            c.execute("UPDATE tracks SET error_code='E_NOT_MP3' WHERE id=?1", [b])?;
            c.execute("UPDATE tracks SET fp_bytes=5 WHERE id=?1", [d])?;
            restore_previous_status(c, &[a, b, d, e])?;
            let st = |id: i64| -> String {
                c.query_row("SELECT status FROM tracks WHERE id=?1", [id], |r| r.get(0))
                    .unwrap()
            };
            assert_eq!(
                (
                    st(a).as_str(),
                    st(b).as_str(),
                    st(d).as_str(),
                    st(e).as_str()
                ),
                ("outdated", "failed", "compiled", "new")
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn track_row_json_shape() {
        let (_d, db) = test_db();
        db.write(|c| {
            let id = insert_test_track(c, "x.mp3", "new", 5);
            let v = c.query_row(
                &format!("SELECT {TRACK_COLS} FROM tracks WHERE id=?1"),
                [id],
                track_json,
            )?;
            for k in [
                "id",
                "name",
                "size",
                "duration_ms",
                "duration_exact",
                "status",
                "outdated_reason",
                "error_code",
                "compiled_at_ms",
                "added_at_ms",
                "source_ok",
                "dup",
                "warn_flags",
            ] {
                assert!(v.get(k).is_some(), "missing {k}");
            }
            assert_eq!(v["dup"]["kind"], Value::Null);
            Ok(())
        })
        .unwrap();
    }
}
