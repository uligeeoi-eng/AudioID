//! Collections ("libraries", 00 §7.6, 02 §11): grouping for the user only; recognition and the
//! index never depend on them.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::db::{for_chunks, placeholders};
use crate::error::{ApiError, ErrorCode, Result};
use crate::names::{name_norm, validate_collection_name};

pub const MAX_COLLECTIONS: i64 = 500;

pub fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?)
}

pub fn exists(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM collections WHERE id = ?1", [id], |_| Ok(()))
        .optional()?
        .is_some())
}

pub fn require(conn: &Connection, id: i64) -> Result<()> {
    if exists(conn, id)? {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::NotFound,
            format!("collection {id} not found"),
        ))
    }
}

const ROW_SQL: &str = "SELECT c.id, c.name, c.created_at_ms, \
    (SELECT COUNT(*) FROM collection_tracks ct WHERE ct.collection_id = c.id), \
    (SELECT COUNT(*) FROM collection_tracks ct JOIN tracks t ON t.id = ct.track_id \
        WHERE ct.collection_id = c.id AND t.status = 'compiled'), \
    (SELECT COUNT(*) FROM collection_tracks ct WHERE ct.collection_id = c.id AND NOT EXISTS \
        (SELECT 1 FROM collection_tracks o WHERE o.track_id = ct.track_id AND o.collection_id <> ct.collection_id)) \
    FROM collections c";

fn row_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "name": r.get::<_, String>(1)?,
        "created_at_ms": r.get::<_, i64>(2)?,
        "track_count": r.get::<_, i64>(3)?,
        "compiled_count": r.get::<_, i64>(4)?,
        "exclusive_count": r.get::<_, i64>(5)?,
    }))
}

pub fn get(conn: &Connection, id: i64) -> Result<Value> {
    conn.query_row(&format!("{ROW_SQL} WHERE c.id = ?1"), [id], row_json)
        .optional()?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("collection {id} not found")))
}

/// `collection.list`: `{all:{track_count, compiled_count}, collections:[…]}` sorted by `name_norm`.
pub fn list(conn: &Connection) -> Result<Value> {
    let mut st = conn.prepare(&format!("{ROW_SQL} ORDER BY c.name_norm"))?;
    let rows = st.query_map([], row_json)?;
    let mut collections = Vec::new();
    for r in rows {
        collections.push(r?);
    }
    let (total, compiled): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(status = 'compiled'), 0) FROM tracks",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(
        json!({ "all": { "track_count": total, "compiled_count": compiled }, "collections": collections }),
    )
}

fn name_taken(conn: &Connection, norm: &str, except_id: Option<i64>) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM collections WHERE name_norm = ?1 AND (?2 IS NULL OR id <> ?2)",
            params![norm, except_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn create(conn: &Connection, name: &str, now_ms: i64) -> Result<i64> {
    let name = validate_collection_name(name)?;
    let norm = name_norm(&name);
    if count(conn)? >= MAX_COLLECTIONS {
        return Err(ApiError::new(ErrorCode::State, "collection limit reached")
            .with_details(json!({"reason": "collection_limit"})));
    }
    if name_taken(conn, &norm, None)? {
        return Err(ApiError::new(
            ErrorCode::NameExists,
            "a collection with this name exists",
        ));
    }
    conn.execute(
        "INSERT INTO collections(name, name_norm, created_at_ms) VALUES (?1, ?2, ?3)",
        params![name, norm, now_ms],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    require(conn, id)?;
    let name = validate_collection_name(name)?;
    let norm = name_norm(&name);
    if name_taken(conn, &norm, Some(id))? {
        return Err(ApiError::new(
            ErrorCode::NameExists,
            "a collection with this name exists",
        ));
    }
    conn.execute(
        "UPDATE collections SET name = ?1, name_norm = ?2 WHERE id = ?3",
        params![name, norm, id],
    )?;
    Ok(())
}

/// `INSERT OR IGNORE` membership. Returns how many were actually added.
pub fn add_members(
    conn: &Connection,
    collection_id: i64,
    track_ids: &[i64],
    now_ms: i64,
) -> Result<usize> {
    let mut added = 0;
    let mut st = conn.prepare_cached("INSERT OR IGNORE INTO collection_tracks(collection_id, track_id, added_at_ms) VALUES (?1, ?2, ?3)")?;
    for id in track_ids {
        // A track that vanished meanwhile violates the FK; skip it instead of failing the batch.
        if let Ok(n) = st.execute(params![collection_id, id, now_ms]) {
            added += n;
        }
    }
    Ok(added)
}

pub fn remove_members(conn: &Connection, collection_id: i64, track_ids: &[i64]) -> Result<usize> {
    let n = for_chunks(track_ids, |chunk| {
        let mut args: Vec<rusqlite::types::Value> = vec![collection_id.into()];
        args.extend(chunk.iter().map(|i| rusqlite::types::Value::Integer(*i)));
        Ok(conn.execute(
            &format!(
                "DELETE FROM collection_tracks WHERE collection_id = ? AND track_id IN ({})",
                placeholders(chunk.len())
            ),
            rusqlite::params_from_iter(args),
        )?)
    })?;
    Ok(n.into_iter().sum())
}

/// Tracks that belong to this collection and to no other one (`with_tracks` deletion, 02 §11).
pub fn exclusive_track_ids(conn: &Connection, collection_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT ct.track_id FROM collection_tracks ct WHERE ct.collection_id = ?1 AND NOT EXISTS \
         (SELECT 1 FROM collection_tracks o WHERE o.track_id = ct.track_id AND o.collection_id <> ct.collection_id) \
         ORDER BY ct.track_id",
    )?;
    let rows = st.query_map([collection_id], |r| r.get::<_, i64>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn member_count(conn: &Connection, collection_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM collection_tracks WHERE collection_id = ?1",
        [collection_id],
        |r| r.get(0),
    )?)
}

/// Name for an imported pack: base, then `base (2)`, `base (3)`… until free (00 §7.5).
pub fn unique_name(conn: &Connection, base: &str) -> Result<String> {
    let base = {
        let t: String = base
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(50)
            .collect();
        if t.trim().is_empty() {
            "Імпортована бібліотека".to_string()
        } else {
            t.trim().to_string()
        }
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while name_taken(conn, &name_norm(&candidate), None)? {
        candidate = format!("{base} ({n})");
        n += 1;
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;
    use crate::db::tracks::insert_test_track;

    #[test]
    fn crud_validation_and_uniqueness() {
        let (_d, db) = test_db();
        db.write(|c| {
            let a = create(c, "  Рок  ", 1)?;
            assert_eq!(get(c, a)?["name"], "Рок");
            assert_eq!(
                create(c, "рок", 2).unwrap_err().code,
                ErrorCode::NameExists,
                "case-insensitive for Cyrillic"
            );
            assert_eq!(create(c, "", 2).unwrap_err().code, ErrorCode::BadRequest);
            let b = create(c, "Джаз", 3)?;
            assert_eq!(rename(c, b, "РОК").unwrap_err().code, ErrorCode::NameExists);
            rename(c, b, "Джаз 2")?;
            assert_eq!(rename(c, 999, "x").unwrap_err().code, ErrorCode::NotFound);
            // renaming to its own name in another case is allowed
            rename(c, a, "РОК")?;
            let l = list(c)?;
            assert_eq!(l["collections"].as_array().unwrap().len(), 2);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn limit_of_500() {
        let (_d, db) = test_db();
        db.write(|c| {
            for i in 0..MAX_COLLECTIONS {
                create(c, &format!("c{i}"), 0)?;
            }
            let e = create(c, "one more", 0).unwrap_err();
            assert_eq!(e.code, ErrorCode::State);
            assert_eq!(e.details["reason"], "collection_limit");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn membership_counts_and_exclusivity() {
        let (_d, db) = test_db();
        db.write(|c| {
            let t1 = insert_test_track(c, "a", "compiled", 1);
            let t2 = insert_test_track(c, "b", "new", 2);
            let t3 = insert_test_track(c, "c", "compiled", 3);
            let x = create(c, "X", 0)?;
            let y = create(c, "Y", 0)?;
            assert_eq!(add_members(c, x, &[t1, t2, t3], 0)?, 3);
            assert_eq!(add_members(c, x, &[t1], 0)?, 0, "idempotent");
            assert_eq!(add_members(c, y, &[t3], 0)?, 1);
            assert_eq!(
                add_members(c, y, &[9999], 0)?,
                0,
                "unknown track is skipped"
            );
            let row = get(c, x)?;
            assert_eq!(
                (
                    row["track_count"].as_i64(),
                    row["compiled_count"].as_i64(),
                    row["exclusive_count"].as_i64()
                ),
                (Some(3), Some(2), Some(2))
            );
            assert_eq!(exclusive_track_ids(c, x)?, vec![t1, t2]);
            assert_eq!(remove_members(c, x, &[t1, t2])?, 2);
            assert_eq!(member_count(c, x)?, 1);
            let l = list(c)?;
            assert_eq!(l["all"]["track_count"], 3);
            assert_eq!(l["all"]["compiled_count"], 2);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn deleting_a_collection_cascades_membership_only() {
        let (_d, db) = test_db();
        db.write(|c| {
            let t = insert_test_track(c, "a", "new", 1);
            let x = create(c, "X", 0)?;
            add_members(c, x, &[t], 0)?;
            c.execute("DELETE FROM collections WHERE id = ?1", [x])?;
            assert_eq!(
                c.query_row("SELECT COUNT(*) FROM collection_tracks", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, i64>(0))?,
                1
            );
            // and deleting a track removes it from all collections
            let y = create(c, "Y", 0)?;
            add_members(c, y, &[t], 0)?;
            c.execute("DELETE FROM tracks WHERE id = ?1", [t])?;
            assert_eq!(member_count(c, y)?, 0);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn unique_name_adds_suffixes() {
        let (_d, db) = test_db();
        db.write(|c| {
            assert_eq!(unique_name(c, "Pack")?, "Pack");
            create(c, "Pack", 0)?;
            assert_eq!(unique_name(c, "pack")?, "pack (2)");
            create(c, "pack (2)", 0)?;
            assert_eq!(unique_name(c, "Pack")?, "Pack (3)");
            assert_eq!(unique_name(c, "   ")?, "Імпортована бібліотека");
            Ok(())
        })
        .unwrap();
    }
}
