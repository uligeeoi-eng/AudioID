//! Recognition history (00 §7.2, 02 §9.4). The name is a snapshot: history survives track deletion.

use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Value};

use crate::db::{for_chunks, placeholders};
use crate::error::Result;
use crate::names::{escape_like, name_norm};

/// One recognition to record.
pub struct NewRow<'a> {
    pub ts_ms: i64,
    pub track_id: Option<i64>,
    pub name: &'a str,
    pub score: i64,
    pub position_ms: i64,
    pub notified: bool,
}

/// Inserts a row and trims the table to `max_rows` (oldest first). Returns the new row id.
pub fn insert(conn: &Connection, row: &NewRow, max_rows: i64) -> Result<i64> {
    conn.execute(
        "INSERT INTO history(ts_ms, track_id, track_name, name_norm, score, position_ms, notified) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![row.ts_ms, row.track_id, row.name, name_norm(row.name), row.score, row.position_ms, row.notified as i64],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "DELETE FROM history WHERE id IN (SELECT id FROM history ORDER BY ts_ms DESC, id DESC LIMIT -1 OFFSET ?1)",
        [max_rows],
    )?;
    Ok(id)
}

pub fn list(
    conn: &Connection,
    q: Option<&str>,
    offset: i64,
    limit: i64,
) -> Result<(i64, Vec<Value>)> {
    let (w, args): (&str, Vec<String>) = match q.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => (
            "WHERE name_norm LIKE '%' || ?1 || '%' ESCAPE '\\'",
            vec![escape_like(&name_norm(q))],
        ),
        None => ("", vec![]),
    };
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM history {w}"),
        params_from_iter(args.iter()),
        |r| r.get(0),
    )?;
    let sql = format!(
        "SELECT id, ts_ms, track_id, track_name, score, position_ms FROM history {w} ORDER BY ts_ms DESC, id DESC LIMIT {limit} OFFSET {offset}"
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args.iter()), |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "ts_ms": r.get::<_, i64>(1)?,
            "track_id": r.get::<_, Option<i64>>(2)?,
            "name": r.get::<_, String>(3)?,
            "score": r.get::<_, Option<i64>>(4)?,
            "position_ms": r.get::<_, Option<i64>>(5)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok((total, out))
}

pub fn delete(conn: &Connection, ids: &[i64]) -> Result<usize> {
    let n = for_chunks(ids, |chunk| {
        Ok(conn.execute(
            &format!(
                "DELETE FROM history WHERE id IN ({})",
                placeholders(chunk.len())
            ),
            params_from_iter(chunk.iter()),
        )?)
    })?;
    Ok(n.into_iter().sum())
}

pub fn clear(conn: &Connection) -> Result<usize> {
    Ok(conn.execute("DELETE FROM history", [])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;

    fn row(ts_ms: i64, track_id: Option<i64>, name: &str) -> NewRow<'_> {
        NewRow {
            ts_ms,
            track_id,
            name,
            score: 1,
            position_ms: 1,
            notified: true,
        }
    }

    #[test]
    fn insert_list_search_delete_clear() {
        let (_d, db) = test_db();
        db.write(|c| {
            insert(c, &row(100, None, "Привіт, світе"), 5000)?;
            insert(c, &row(200, None, "Another"), 5000)?;
            let (total, rows) = list(c, None, 0, 50)?;
            assert_eq!(total, 2);
            assert_eq!(rows[0]["name"], "Another", "newest first");
            let (t, r) = list(c, Some("ПРИВІТ"), 0, 50)?;
            assert_eq!((t, r.len()), (1, 1));
            assert_eq!(delete(c, &[rows[0]["id"].as_i64().unwrap()])?, 1);
            assert_eq!(clear(c)?, 1);
            assert_eq!(list(c, None, 0, 50)?.0, 0);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn trimmed_to_max_rows_keeping_the_newest() {
        let (_d, db) = test_db();
        db.write(|c| {
            for i in 0..10 {
                insert(c, &row(i, None, &format!("n{i}")), 4)?;
            }
            let (total, rows) = list(c, None, 0, 50)?;
            assert_eq!(total, 4);
            assert_eq!(rows[0]["name"], "n9");
            assert_eq!(rows[3]["name"], "n6");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn history_survives_track_deletion() {
        let (_d, db) = test_db();
        db.write(|c| {
            let t = crate::db::tracks::insert_test_track(c, "song", "compiled", 1);
            insert(c, &row(1, Some(t), "song"), 100)?;
            c.execute("DELETE FROM tracks WHERE id = ?1", [t])?;
            let (_, rows) = list(c, None, 0, 10)?;
            assert_eq!(rows[0]["track_id"], serde_json::Value::Null);
            assert_eq!(rows[0]["name"], "song");
            Ok(())
        })
        .unwrap();
    }
}
