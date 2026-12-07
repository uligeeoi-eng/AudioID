-- DB_SCHEMA_VERSION = 1 (00 §7.2). PRAGMAs are applied by the opener, not here.

CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE tracks (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  uri             TEXT NOT NULL UNIQUE,
  uri_kind        TEXT NOT NULL CHECK (uri_kind IN ('saf_doc','saf_tree','staged','none')),
  display_name    TEXT NOT NULL,
  name_norm       TEXT NOT NULL,
  name_sort       TEXT NOT NULL,
  size_bytes      INTEGER NOT NULL,
  src_mtime_ms    INTEGER,
  duration_ms     INTEGER,
  duration_exact  INTEGER NOT NULL DEFAULT 0,
  content_hash    BLOB,
  status          TEXT NOT NULL CHECK (status IN ('new','queued','compiling','compiled','failed','outdated','duplicate')),
  outdated_reason TEXT CHECK (outdated_reason IN ('file_changed','algo_updated') OR outdated_reason IS NULL),
  error_code      TEXT, error_message TEXT,
  warn_flags      INTEGER NOT NULL DEFAULT 0,
  attempts        INTEGER NOT NULL DEFAULT 0,
  queue_pos       INTEGER,
  source_ok       INTEGER NOT NULL DEFAULT 1,
  algo_version    INTEGER,
  fp_count        INTEGER, fp_bytes INTEGER, fp_crc32 INTEGER,
  compiled_at_ms  INTEGER,
  added_at_ms     INTEGER NOT NULL,
  dup_of          INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  dup_group       INTEGER
);
CREATE INDEX idx_tracks_status ON tracks(status);
CREATE INDEX idx_tracks_name_sort ON tracks(name_sort);
CREATE INDEX idx_tracks_hash ON tracks(content_hash);
CREATE INDEX idx_tracks_queue ON tracks(queue_pos) WHERE queue_pos IS NOT NULL;

CREATE TABLE history (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms       INTEGER NOT NULL,
  track_id    INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  track_name  TEXT NOT NULL,
  name_norm   TEXT NOT NULL,
  score       INTEGER,
  position_ms INTEGER,
  notified    INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX idx_history_ts ON history(ts_ms DESC);

CREATE TABLE collections (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  name          TEXT NOT NULL,
  name_norm     TEXT NOT NULL UNIQUE,
  created_at_ms INTEGER NOT NULL
);
CREATE TABLE collection_tracks (
  collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
  track_id      INTEGER NOT NULL REFERENCES tracks(id)      ON DELETE CASCADE,
  added_at_ms   INTEGER NOT NULL,
  PRIMARY KEY (collection_id, track_id)
);
CREATE INDEX idx_ct_track ON collection_tracks(track_id);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
