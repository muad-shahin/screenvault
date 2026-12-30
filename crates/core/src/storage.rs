//! Frame storage and full-text search.
//!
//! [`FrameStore`] is the always-compiled interface the pipeline uses.
//! [`InMemoryStore`] backs tests/demo; [`SqliteStore`] (feature
//! `storage`, rusqlite bundled) is production:
//!
//! - WAL journal, `user_version = 1` schema versioning.
//! - `frames` table + `word_boxes_json` (boxes are only read whole, with
//!   their frame — a separate table would buy nothing) + `image_bytes`
//!   (disk-budget pruning without stat-ing files).
//! - External-content FTS5 table over a normalized `search_text` shadow
//!   column (OCR text + window title + app name), with
//!   `tokenize='unicode61 remove_diacritics 2'`, kept in sync by
//!   insert/update/delete triggers. unicode61 handles Arabic and English
//!   tokenization; `remove_diacritics 2` folds Latin accents, and
//!   [`normalize_search_text`] additionally strips Arabic harakat /
//!   tatweel and folds alef variants (which unicode61 does not), so
//!   unvocalized queries match vocalized OCR text and vice versa.
//! - `settings` key/value table; settings stored as one JSON document so
//!   new fields never need a migration.

use crate::error::Result;
use crate::types::{FrameRecord, Settings};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    Newest,
    Relevance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub frame: FrameRecord,
    /// OCR excerpt with matches wrapped in `<mark>...</mark>`.
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    pub results: Vec<SearchHit>,
    /// Total matches before `limit`.
    pub total: i64,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStat {
    pub app_process: String,
    pub app_display_name: String,
    pub frame_count: i64,
    pub image_bytes: i64,
    /// Estimated active time: frames × capture interval. A floor, not a
    /// measurement — static-screen time is diff-skipped and uncounted.
    pub estimated_active_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HourlyActivity {
    /// Hour of day in UTC (0..=23); UI converts for display.
    pub hour_utc: u8,
    pub frame_count: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Totals {
    pub frame_count: i64,
    pub approx_words: i64,
    pub image_bytes: i64,
}

/// Storage interface used by the pipeline. Deletion methods return the
/// image relative paths so the caller can remove the files — the store
/// itself never touches the filesystem (except the DB file).
pub trait FrameStore {
    /// Insert a frame (its `id` is ignored), returning the assigned id.
    fn insert_frame(&mut self, frame: &FrameRecord) -> Result<i64>;
    fn get_frame(&self, id: i64) -> Result<Option<FrameRecord>>;
    /// Frames in `[since_ms, until_ms]` (either bound optional), newest
    /// first, paged by `limit`/`offset`.
    fn list_frames(
        &self,
        since_ms: Option<i64>,
        until_ms: Option<i64>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<FrameRecord>>;
    /// Delete one frame; returns its image rel path if it existed.
    fn delete_frame(&mut self, id: i64) -> Result<Option<String>>;
    /// Delete frames older than `retention_days`, then oldest-first until
    /// total image bytes fit `max_disk_bytes`. Returns deleted rel paths.
    fn prune(
        &mut self,
        retention_days: u32,
        max_disk_bytes: u64,
        now_ms: i64,
    ) -> Result<Vec<String>>;
    /// Delete every frame; returns all image rel paths.
    fn wipe_all(&mut self) -> Result<Vec<String>>;
    fn totals(&self) -> Result<Totals>;
    fn load_settings(&self) -> Result<Option<Settings>>;
    fn save_settings(&mut self, settings: &Settings) -> Result<()>;
}

/// Normalize text for the FTS index and for queries (both sides must use
/// the same transform): strip Arabic harakat (U+064B..=U+065F, U+0670)
/// and tatweel (U+0640), and fold alef variants (أ إ آ ٱ) to bare ا.
/// SQLite's `remove_diacritics 2` folds Latin accents but NOT Arabic
/// vowel marks, hence this shadow-text normalization. ة/ى are left
/// alone so snippets keep their natural spelling.
pub fn normalize_search_text(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}' => None,
            'أ' | 'إ' | 'آ' | 'ٱ' => Some('ا'),
            _ => Some(c),
        })
        .collect()
}

/// Build a safe FTS5 MATCH expression from raw user input.
///
/// - Bare terms become quoted prefix terms: `hello` -> `"hello"*`
///   (type-ahead search; also makes Arabic prefix matching work).
/// - `"quoted text"` becomes an exact phrase: `"quoted text"`.
/// - Terms are joined with AND.
/// - FTS5 syntax characters in user input (`*`, `OR`, `NEAR(...)`,
///   column filters, stray quotes) are neutralized by quoting; embedded
///   quotes are doubled per FTS5 rules. Terms with no alphanumeric
///   character (pure punctuation) are dropped, since they tokenize to
///   nothing and would make MATCH error.
/// - Returns `None` when nothing searchable remains (caller browses).
pub fn build_fts_query(input: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c == '"' {
            chars.next();
            let phrase: String = chars.by_ref().take_while(|&c| c != '"').collect();
            let phrase = normalize_search_text(phrase.trim());
            let phrase = phrase.trim();
            if phrase.chars().any(|c| c.is_alphanumeric()) {
                parts.push(format!("\"{}\"", phrase.replace('"', "\"\"")));
            }
        } else if c.is_whitespace() {
            chars.next();
        } else {
            let term: String = chars
                .by_ref()
                .take_while(|&c| !c.is_whitespace() && c != '"')
                .collect();
            let term = normalize_search_text(&term);
            if term.chars().any(|c| c.is_alphanumeric()) {
                parts.push(format!("\"{}\"*", term.replace('"', "\"\"")));
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" AND "))
    }
}

/// In-memory store for tests and demo mode. No FTS; search is a
/// case-insensitive substring scan (good enough for a demo, never used
/// in production).
#[derive(Debug, Default)]
pub struct InMemoryStore {
    frames: Vec<FrameRecord>,
    next_id: i64,
    settings: Option<Settings>,
}

impl InMemoryStore {
    pub fn new() -> Self {
        Self {
            frames: Vec::new(),
            next_id: 1,
            settings: None,
        }
    }

    pub fn search(&self, query: &str, limit: u32) -> SearchResults {
        let started = std::time::Instant::now();
        let needle = query.to_lowercase();
        let mut hits: Vec<SearchHit> = self
            .frames
            .iter()
            .filter(|f| {
                needle.is_empty()
                    || f.ocr_text.to_lowercase().contains(&needle)
                    || f.window_title.to_lowercase().contains(&needle)
            })
            .map(|f| SearchHit {
                snippet: f.ocr_text.chars().take(160).collect(),
                frame: f.clone(),
            })
            .collect();
        hits.sort_by_key(|h| std::cmp::Reverse(h.frame.captured_at_ms));
        let total = hits.len() as i64;
        hits.truncate(limit.max(1) as usize);
        SearchResults {
            results: hits,
            total,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        }
    }
}

impl FrameStore for InMemoryStore {
    fn insert_frame(&mut self, frame: &FrameRecord) -> Result<i64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut stored = frame.clone();
        stored.id = id;
        self.frames.push(stored);
        Ok(id)
    }

    fn get_frame(&self, id: i64) -> Result<Option<FrameRecord>> {
        Ok(self.frames.iter().find(|f| f.id == id).cloned())
    }

    fn list_frames(
        &self,
        since_ms: Option<i64>,
        until_ms: Option<i64>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<FrameRecord>> {
        let mut out: Vec<FrameRecord> = self
            .frames
            .iter()
            .filter(|f| since_ms.is_none_or(|s| f.captured_at_ms >= s))
            .filter(|f| until_ms.is_none_or(|u| f.captured_at_ms <= u))
            .cloned()
            .collect();
        out.sort_by_key(|f| std::cmp::Reverse(f.captured_at_ms));
        Ok(out
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    fn delete_frame(&mut self, id: i64) -> Result<Option<String>> {
        if let Some(pos) = self.frames.iter().position(|f| f.id == id) {
            Ok(Some(self.frames.remove(pos).image_rel_path))
        } else {
            Ok(None)
        }
    }

    fn prune(
        &mut self,
        retention_days: u32,
        max_disk_bytes: u64,
        now_ms: i64,
    ) -> Result<Vec<String>> {
        let cutoff = now_ms - retention_days as i64 * 86_400_000;
        let mut deleted = Vec::new();
        self.frames.retain(|f| {
            if f.captured_at_ms < cutoff {
                deleted.push(f.image_rel_path.clone());
                false
            } else {
                true
            }
        });
        // Oldest first until under budget.
        self.frames.sort_by_key(|f| f.captured_at_ms);
        let mut total: u64 = self.frames.iter().map(|f| f.image_bytes).sum();
        while total > max_disk_bytes && !self.frames.is_empty() {
            let oldest = self.frames.remove(0);
            total -= oldest.image_bytes;
            deleted.push(oldest.image_rel_path);
        }
        Ok(deleted)
    }

    fn wipe_all(&mut self) -> Result<Vec<String>> {
        Ok(self.frames.drain(..).map(|f| f.image_rel_path).collect())
    }

    fn totals(&self) -> Result<Totals> {
        Ok(Totals {
            frame_count: self.frames.len() as i64,
            approx_words: self.frames.iter().map(|f| f.word_count() as i64).sum(),
            image_bytes: self.frames.iter().map(|f| f.image_bytes as i64).sum(),
        })
    }

    fn load_settings(&self) -> Result<Option<Settings>> {
        Ok(self.settings.clone())
    }

    fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        self.settings = Some(settings.clone());
        Ok(())
    }
}

#[cfg(feature = "storage")]
pub use sqlite::SqliteStore;

#[cfg(feature = "storage")]
mod sqlite {
    use super::*;
    use crate::error::Error;
    use rusqlite::types::Value;
    use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
    use std::path::Path;

    const SCHEMA: &str = "
        CREATE TABLE IF NOT EXISTS frames (
            id INTEGER PRIMARY KEY,
            captured_at_ms INTEGER NOT NULL,
            app_process TEXT NOT NULL DEFAULT '',
            app_display_name TEXT NOT NULL DEFAULT '',
            window_title TEXT NOT NULL DEFAULT '',
            image_rel_path TEXT NOT NULL,
            image_width INTEGER NOT NULL,
            image_height INTEGER NOT NULL,
            image_bytes INTEGER NOT NULL DEFAULT 0,
            ocr_text TEXT NOT NULL DEFAULT '',
            word_boxes_json TEXT NOT NULL DEFAULT '[]',
            -- Normalized shadow text actually indexed by FTS5:
            -- normalize_search_text(ocr_text + title + app). Snippets are
            -- drawn from this column, so they show unvocalized Arabic.
            search_text TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_frames_captured ON frames(captured_at_ms);
        CREATE INDEX IF NOT EXISTS idx_frames_app ON frames(app_process);
        CREATE VIRTUAL TABLE IF NOT EXISTS frames_fts USING fts5(
            search_text,
            content='frames', content_rowid='id',
            tokenize='unicode61 remove_diacritics 2'
        );
        CREATE TRIGGER IF NOT EXISTS frames_ai AFTER INSERT ON frames BEGIN
            INSERT INTO frames_fts(rowid, search_text)
            VALUES (new.id, new.search_text);
        END;
        CREATE TRIGGER IF NOT EXISTS frames_ad AFTER DELETE ON frames BEGIN
            INSERT INTO frames_fts(frames_fts, rowid, search_text)
            VALUES ('delete', old.id, old.search_text);
        END;
        CREATE TRIGGER IF NOT EXISTS frames_au AFTER UPDATE ON frames BEGIN
            INSERT INTO frames_fts(frames_fts, rowid, search_text)
            VALUES ('delete', old.id, old.search_text);
            INSERT INTO frames_fts(rowid, search_text)
            VALUES (new.id, new.search_text);
        END;
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
    ";

    const FRAME_COLUMNS: &str = "id, captured_at_ms, app_process, app_display_name, \
        window_title, image_rel_path, image_width, image_height, image_bytes, \
        ocr_text, word_boxes_json";

    fn search_text_for(frame: &FrameRecord) -> String {
        normalize_search_text(&format!(
            "{}\n{}\n{}",
            frame.ocr_text, frame.window_title, frame.app_display_name
        ))
    }

    fn row_to_frame(row: &Row) -> rusqlite::Result<FrameRecord> {
        let word_boxes_json: String = row.get(10)?;
        Ok(FrameRecord {
            id: row.get(0)?,
            captured_at_ms: row.get(1)?,
            app_process: row.get(2)?,
            app_display_name: row.get(3)?,
            window_title: row.get(4)?,
            image_rel_path: row.get(5)?,
            image_width: row.get::<_, i64>(6)? as u32,
            image_height: row.get::<_, i64>(7)? as u32,
            image_bytes: row.get::<_, i64>(8)? as u64,
            ocr_text: row.get(9)?,
            // Corrupt JSON degrades to no boxes rather than failing reads.
            word_boxes: serde_json::from_str(&word_boxes_json).unwrap_or_default(),
        })
    }

    pub struct SqliteStore {
        conn: Connection,
    }

    impl SqliteStore {
        pub fn open(path: &Path) -> Result<Self> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let conn = Connection::open(path)?;
            Self::init(conn)
        }

        pub fn open_in_memory() -> Result<Self> {
            Self::init(Connection::open_in_memory()?)
        }

        fn init(conn: Connection) -> Result<Self> {
            // WAL: capture writes never block search reads. (In-memory
            // DBs report journal_mode=memory; harmless.)
            let _: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
            conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
            conn.execute_batch(SCHEMA)?;
            conn.pragma_update(None, "user_version", 1)?;
            Ok(Self { conn })
        }

        /// Bulk insert in one transaction (imports, benchmark seeding).
        pub fn insert_frames_bulk(&mut self, frames: &[FrameRecord]) -> Result<Vec<i64>> {
            let tx = self.conn.transaction()?;
            let mut ids = Vec::with_capacity(frames.len());
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO frames (captured_at_ms, app_process, app_display_name,
                        window_title, image_rel_path, image_width, image_height,
                        image_bytes, ocr_text, word_boxes_json, search_text)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                )?;
                for f in frames {
                    stmt.execute(params![
                        f.captured_at_ms,
                        f.app_process,
                        f.app_display_name,
                        f.window_title,
                        f.image_rel_path,
                        f.image_width as i64,
                        f.image_height as i64,
                        f.image_bytes as i64,
                        f.ocr_text,
                        serde_json::to_string(&f.word_boxes)?,
                        search_text_for(f),
                    ])?;
                    ids.push(tx.last_insert_rowid());
                }
            }
            tx.commit()?;
            Ok(ids)
        }

        /// Full-text search. Empty/punctuation-only `query` browses newest
        /// frames (snippet = OCR excerpt). `app_filter` matches process
        /// name or display name exactly.
        pub fn search(
            &self,
            query: &str,
            app_filter: Option<&str>,
            since_ms: Option<i64>,
            until_ms: Option<i64>,
            limit: u32,
            sort: SortOrder,
        ) -> Result<SearchResults> {
            let started = std::time::Instant::now();
            let limit = limit.clamp(1, 500) as i64;

            let mut filters = String::new();
            let mut values: Vec<Value> = Vec::new();
            if let Some(app) = app_filter.filter(|a| !a.is_empty()) {
                filters.push_str(" AND (f.app_process = ? OR f.app_display_name = ?)");
                values.push(Value::Text(app.to_string()));
                values.push(Value::Text(app.to_string()));
            }
            if let Some(since) = since_ms {
                filters.push_str(" AND f.captured_at_ms >= ?");
                values.push(Value::Integer(since));
            }
            if let Some(until) = until_ms {
                filters.push_str(" AND f.captured_at_ms <= ?");
                values.push(Value::Integer(until));
            }

            let (total, results) = match build_fts_query(query) {
                Some(fts_query) => {
                    let mut count_values = vec![Value::Text(fts_query.clone())];
                    count_values.extend(values.iter().cloned());
                    let total: i64 = self.conn.query_row(
                        &format!(
                            "SELECT COUNT(*) FROM frames_fts \
                             JOIN frames f ON f.id = frames_fts.rowid \
                             WHERE frames_fts MATCH ?{filters}"
                        ),
                        params_from_iter(count_values),
                        |r| r.get(0),
                    )?;

                    // Rank/limit in a subquery, snippet only for the
                    // returned page: a flat query computing snippet()
                    // before LIMIT evaluates it for EVERY match
                    // (measured ~190ms at 10k frames matching one term;
                    // this shape measures ~15ms).
                    let (sort_key, inner_order) = match sort {
                        SortOrder::Relevance => (
                            "bm25(frames_fts)",
                            "bm25(frames_fts) ASC, f.captured_at_ms DESC",
                        ),
                        SortOrder::Newest => ("-f.captured_at_ms", "f.captured_at_ms DESC"),
                    };
                    let cols = FRAME_COLUMNS
                        .split(", ")
                        .map(|c| format!("f.{c}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let sql = format!(
                        "SELECT {cols}, \
                            snippet(frames_fts, 0, '<mark>', '</mark>', '…', 12) \
                         FROM (SELECT f.id AS rid, {sort_key} AS sort_key \
                               FROM frames_fts \
                               JOIN frames f ON f.id = frames_fts.rowid \
                               WHERE frames_fts MATCH ?{filters} \
                               ORDER BY {inner_order} LIMIT ?) ids \
                         JOIN frames_fts ON frames_fts.rowid = ids.rid \
                         JOIN frames f ON f.id = ids.rid \
                         WHERE frames_fts MATCH ? \
                         ORDER BY ids.sort_key ASC, f.captured_at_ms DESC"
                    );
                    let mut query_values = vec![Value::Text(fts_query.clone())];
                    query_values.extend(values);
                    query_values.push(Value::Integer(limit));
                    query_values.push(Value::Text(fts_query));
                    let mut stmt = self.conn.prepare(&sql)?;
                    let rows = stmt.query_map(params_from_iter(query_values), |row| {
                        Ok(SearchHit {
                            frame: row_to_frame(row)?,
                            snippet: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                        })
                    })?;
                    let mut results = Vec::new();
                    for hit in rows {
                        results.push(hit?);
                    }
                    (total, results)
                }
                None => {
                    let total: i64 = self.conn.query_row(
                        &format!("SELECT COUNT(*) FROM frames f WHERE 1=1{filters}"),
                        params_from_iter(values.iter().cloned()),
                        |r| r.get(0),
                    )?;
                    let mut query_values = values;
                    query_values.push(Value::Integer(limit));
                    let mut stmt = self.conn.prepare(&format!(
                        "SELECT {FRAME_COLUMNS} FROM frames f WHERE 1=1{filters} \
                         ORDER BY f.captured_at_ms DESC LIMIT ?"
                    ))?;
                    let rows = stmt.query_map(params_from_iter(query_values), row_to_frame)?;
                    let mut results = Vec::new();
                    for frame in rows {
                        let frame = frame?;
                        let snippet: String = frame.ocr_text.chars().take(160).collect();
                        results.push(SearchHit { frame, snippet });
                    }
                    (total, results)
                }
            };

            Ok(SearchResults {
                results,
                total,
                elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            })
        }

        /// Per-app frame counts and estimated active time, most frames
        /// first.
        pub fn app_stats(&self, capture_interval_secs: u32) -> Result<Vec<AppStat>> {
            let mut stmt = self.conn.prepare(
                "SELECT app_process, MAX(app_display_name), COUNT(*),
                        COALESCE(SUM(image_bytes), 0)
                 FROM frames GROUP BY app_process ORDER BY COUNT(*) DESC",
            )?;
            let rows = stmt.query_map([], |row| {
                let frame_count: i64 = row.get(2)?;
                Ok(AppStat {
                    app_process: row.get(0)?,
                    app_display_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    frame_count,
                    image_bytes: row.get(3)?,
                    estimated_active_ms: frame_count * capture_interval_secs as i64 * 1000,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        }

        /// Frame counts by UTC hour of day (all 24 hours, zero-filled),
        /// optionally only since `since_ms`.
        pub fn hourly_activity(&self, since_ms: Option<i64>) -> Result<Vec<HourlyActivity>> {
            let mut counts = [0i64; 24];
            let mut stmt = self.conn.prepare(
                "SELECT CAST(strftime('%H', captured_at_ms / 1000, 'unixepoch') AS INTEGER),
                        COUNT(*)
                 FROM frames WHERE (?1 IS NULL OR captured_at_ms >= ?1)
                 GROUP BY 1",
            )?;
            let rows = stmt.query_map(params![since_ms], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (hour, count) = row?;
                if (0..24).contains(&hour) {
                    counts[hour as usize] = count;
                }
            }
            Ok((0..24)
                .map(|h| HourlyActivity {
                    hour_utc: h as u8,
                    frame_count: counts[h],
                })
                .collect())
        }
    }

    impl FrameStore for SqliteStore {
        fn insert_frame(&mut self, frame: &FrameRecord) -> Result<i64> {
            self.conn.execute(
                "INSERT INTO frames (captured_at_ms, app_process, app_display_name,
                    window_title, image_rel_path, image_width, image_height,
                    image_bytes, ocr_text, word_boxes_json, search_text)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    frame.captured_at_ms,
                    frame.app_process,
                    frame.app_display_name,
                    frame.window_title,
                    frame.image_rel_path,
                    frame.image_width as i64,
                    frame.image_height as i64,
                    frame.image_bytes as i64,
                    frame.ocr_text,
                    serde_json::to_string(&frame.word_boxes)?,
                    search_text_for(frame),
                ],
            )?;
            Ok(self.conn.last_insert_rowid())
        }

        fn get_frame(&self, id: i64) -> Result<Option<FrameRecord>> {
            let mut stmt = self
                .conn
                .prepare(&format!("SELECT {FRAME_COLUMNS} FROM frames WHERE id = ?1"))?;
            Ok(stmt.query_row(params![id], row_to_frame).optional()?)
        }

        fn list_frames(
            &self,
            since_ms: Option<i64>,
            until_ms: Option<i64>,
            limit: u32,
            offset: u32,
        ) -> Result<Vec<FrameRecord>> {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT {FRAME_COLUMNS} FROM frames
                 WHERE (?1 IS NULL OR captured_at_ms >= ?1)
                   AND (?2 IS NULL OR captured_at_ms <= ?2)
                 ORDER BY captured_at_ms DESC LIMIT ?3 OFFSET ?4"
            ))?;
            let rows = stmt.query_map(
                params![since_ms, until_ms, limit as i64, offset as i64],
                row_to_frame,
            )?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        }

        fn delete_frame(&mut self, id: i64) -> Result<Option<String>> {
            let path: Option<String> = self
                .conn
                .query_row(
                    "SELECT image_rel_path FROM frames WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if path.is_some() {
                self.conn
                    .execute("DELETE FROM frames WHERE id = ?1", params![id])?;
            }
            Ok(path)
        }

        fn prune(
            &mut self,
            retention_days: u32,
            max_disk_bytes: u64,
            now_ms: i64,
        ) -> Result<Vec<String>> {
            let cutoff = now_ms - retention_days as i64 * 86_400_000;
            let mut deleted: Vec<String> = Vec::new();

            // 1) Age-based: everything past retention.
            {
                let mut stmt = self.conn.prepare(
                    "SELECT id, image_rel_path FROM frames
                     WHERE captured_at_ms < ?1 ORDER BY captured_at_ms ASC",
                )?;
                let rows = stmt.query_map(params![cutoff], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut ids = Vec::new();
                for row in rows {
                    let (id, path) = row?;
                    ids.push(id);
                    deleted.push(path);
                }
                drop(stmt);
                for id in ids {
                    self.conn
                        .execute("DELETE FROM frames WHERE id = ?1", params![id])?;
                }
            }

            // 2) Budget-based: oldest first (FIFO) until under the cap.
            let mut total: i64 = self.conn.query_row(
                "SELECT COALESCE(SUM(image_bytes), 0) FROM frames",
                [],
                |r| r.get(0),
            )?;
            while total > max_disk_bytes as i64 {
                let oldest: Option<(i64, String, i64)> = self
                    .conn
                    .query_row(
                        "SELECT id, image_rel_path, image_bytes FROM frames
                         ORDER BY captured_at_ms ASC, id ASC LIMIT 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let Some((id, path, bytes)) = oldest else {
                    break;
                };
                self.conn
                    .execute("DELETE FROM frames WHERE id = ?1", params![id])?;
                total -= bytes;
                deleted.push(path);
            }
            Ok(deleted)
        }

        fn wipe_all(&mut self) -> Result<Vec<String>> {
            let mut stmt = self
                .conn
                .prepare("SELECT image_rel_path FROM frames ORDER BY id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut paths = Vec::new();
            for row in rows {
                paths.push(row?);
            }
            drop(stmt);
            self.conn.execute("DELETE FROM frames", [])?;
            Ok(paths)
        }

        fn totals(&self) -> Result<Totals> {
            // Approx words: spaces+1 per non-empty text. Close enough for
            // a stats display; exact count would need scanning in Rust.
            let totals = self.conn.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(CASE WHEN trim(ocr_text) = '' THEN 0
                            ELSE length(trim(ocr_text))
                               - length(replace(trim(ocr_text), ' ', '')) + 1
                        END), 0),
                        COALESCE(SUM(image_bytes), 0)
                 FROM frames",
                [],
                |r| {
                    Ok(Totals {
                        frame_count: r.get(0)?,
                        approx_words: r.get(1)?,
                        image_bytes: r.get(2)?,
                    })
                },
            )?;
            Ok(totals)
        }

        fn load_settings(&self) -> Result<Option<Settings>> {
            let json: Option<String> = self
                .conn
                .query_row(
                    "SELECT value FROM settings WHERE key = 'settings'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            match json {
                Some(json) => {
                    let settings: Settings = serde_json::from_str(&json)
                        .map_err(|e| Error::Storage(format!("corrupt settings JSON: {e}")))?;
                    Ok(Some(settings.clamped()))
                }
                None => Ok(None),
            }
        }

        fn save_settings(&mut self, settings: &Settings) -> Result<()> {
            self.conn.execute(
                "INSERT INTO settings (key, value) VALUES ('settings', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![serde_json::to_string(settings)?],
            )?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WordBox;

    pub(crate) fn sample_frame(captured_at_ms: i64, ocr_text: &str) -> FrameRecord {
        FrameRecord {
            id: 0,
            captured_at_ms,
            app_process: "chrome.exe".into(),
            app_display_name: "Chrome".into(),
            window_title: "Example tab".into(),
            image_rel_path: format!("frames/test/{captured_at_ms}.webp"),
            image_width: 1920,
            image_height: 1080,
            image_bytes: 100_000,
            ocr_text: ocr_text.into(),
            word_boxes: vec![WordBox {
                text: "hello".into(),
                x: 0.1,
                y: 0.1,
                width: 0.1,
                height: 0.05,
            }],
        }
    }

    #[test]
    fn fts_query_building() {
        assert_eq!(build_fts_query("hello").unwrap(), "\"hello\"*");
        assert_eq!(
            build_fts_query("hello world").unwrap(),
            "\"hello\"* AND \"world\"*"
        );
        assert_eq!(
            build_fts_query("\"exact phrase\" tail").unwrap(),
            "\"exact phrase\" AND \"tail\"*"
        );
        // Arabic terms prefix-search the same way.
        assert_eq!(build_fts_query("مرحبا").unwrap(), "\"مرحبا\"*");
        // FTS5 syntax injection is neutralized by quoting.
        assert_eq!(
            build_fts_query("a OR b").unwrap(),
            "\"a\"* AND \"OR\"* AND \"b\"*"
        );
        assert_eq!(
            build_fts_query("NEAR(x y)").unwrap(),
            "\"NEAR(x\"* AND \"y)\"*"
        );
        assert_eq!(
            build_fts_query("title:secret").unwrap(),
            "\"title:secret\"*"
        );
        // Nothing searchable.
        assert!(build_fts_query("").is_none());
        assert!(build_fts_query("  *** --- ").is_none());
    }

    #[test]
    fn in_memory_store_roundtrip_and_prune() {
        let mut store = InMemoryStore::new();
        let id1 = store
            .insert_frame(&sample_frame(1_000, "old frame"))
            .unwrap();
        store
            .insert_frame(&sample_frame(2_000, "newer مرحبا"))
            .unwrap();
        assert_eq!(store.get_frame(id1).unwrap().unwrap().ocr_text, "old frame");
        assert_eq!(store.list_frames(None, None, 10, 0).unwrap().len(), 2);
        assert_eq!(store.search("مرحبا", 10).total, 1);

        // Retention: now = 31 days after t=2000, keep 30 days -> both go.
        let deleted = store.prune(30, u64::MAX, 2_000 + 31 * 86_400_000).unwrap();
        assert_eq!(deleted.len(), 2);
        assert_eq!(store.totals().unwrap().frame_count, 0);
    }

    #[cfg(feature = "storage")]
    mod sqlite_tests {
        use super::*;

        fn store_with_frames() -> SqliteStore {
            let mut store = SqliteStore::open_in_memory().unwrap();
            store
                .insert_frame(&sample_frame(
                    1_000,
                    "Hello world, this is a ScreenVault test document",
                ))
                .unwrap();
            store
                .insert_frame(&sample_frame(
                    2_000,
                    "مرحبا بالعالم هذا اختبار للبحث بالعربية",
                ))
                .unwrap();
            let mut other_app = sample_frame(3_000, "Invoice total due مرحبا");
            other_app.app_process = "Code.exe".into();
            other_app.app_display_name = "Code".into();
            other_app.window_title = "فاتورة - invoice.md".into();
            store.insert_frame(&other_app).unwrap();
            store
        }

        #[test]
        fn insert_get_list_delete_and_fts_sync() {
            let mut store = store_with_frames();
            let frame = store.get_frame(1).unwrap().unwrap();
            assert_eq!(frame.app_process, "chrome.exe");
            assert_eq!(frame.word_boxes.len(), 1);
            assert_eq!(store.list_frames(None, None, 10, 0).unwrap().len(), 3);
            assert_eq!(
                store.list_frames(Some(1_500), Some(2_500), 10, 0).unwrap()[0].id,
                2
            );

            // Delete removes the frame from FTS too (trigger sync).
            let path = store.delete_frame(1).unwrap().unwrap();
            assert!(path.ends_with("1000.webp"));
            let results = store
                .search("ScreenVault", None, None, None, 10, SortOrder::Newest)
                .unwrap();
            assert_eq!(results.total, 0);
            assert!(store.delete_frame(999).unwrap().is_none());
        }

        #[test]
        fn search_english_arabic_prefix_phrase_and_snippet() {
            let store = store_with_frames();

            let r = store
                .search("hello", None, None, None, 10, SortOrder::Newest)
                .unwrap();
            assert_eq!(r.total, 1);
            assert!(r.results[0].snippet.contains("<mark>Hello</mark>"));

            // Prefix: partial English and Arabic terms match.
            assert_eq!(
                store
                    .search("screenv", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            let arabic = store
                .search("مرح", None, None, None, 10, SortOrder::Newest)
                .unwrap();
            assert_eq!(arabic.total, 2);
            assert!(arabic.results[0].snippet.contains("<mark>"));

            // Exact phrase.
            assert_eq!(
                store
                    .search("\"مرحبا بالعالم\"", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            assert_eq!(
                store
                    .search("\"بالعالم مرحبا\"", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                0
            );

            // AND semantics across languages.
            assert_eq!(
                store
                    .search("invoice مرحبا", None, None, None, 10, SortOrder::Relevance)
                    .unwrap()
                    .total,
                1
            );

            // Window title is searchable too.
            assert_eq!(
                store
                    .search("فاتورة", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
        }

        #[test]
        fn search_filters_and_browse_mode() {
            let store = store_with_frames();
            assert_eq!(
                store
                    .search("مرحبا", Some("Code.exe"), None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            assert_eq!(
                store
                    .search("مرحبا", Some("Code"), None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            assert_eq!(
                store
                    .search("مرحبا", None, Some(2_500), None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            // Empty query browses newest first.
            let browse = store
                .search("", None, None, None, 2, SortOrder::Newest)
                .unwrap();
            assert_eq!(browse.total, 3);
            assert_eq!(browse.results.len(), 2);
            assert_eq!(browse.results[0].frame.id, 3);
        }

        #[test]
        fn diacritics_are_folded() {
            let mut store = SqliteStore::open_in_memory().unwrap();
            // Vocalized Arabic (harakat) + accented Latin.
            store
                .insert_frame(&sample_frame(1_000, "مَرْحَبًا café résumé"))
                .unwrap();
            assert_eq!(
                store
                    .search("مرحبا", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
            assert_eq!(
                store
                    .search("cafe resume", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                1
            );
        }

        #[test]
        fn stats_totals_hourly() {
            let store = store_with_frames();
            let totals = store.totals().unwrap();
            assert_eq!(totals.frame_count, 3);
            assert_eq!(totals.image_bytes, 300_000);
            assert!(totals.approx_words > 10);

            let apps = store.app_stats(3).unwrap();
            assert_eq!(apps.len(), 2);
            assert_eq!(apps[0].app_process, "chrome.exe");
            assert_eq!(apps[0].frame_count, 2);
            assert_eq!(apps[0].estimated_active_ms, 2 * 3 * 1000);

            let hourly = store.hourly_activity(None).unwrap();
            assert_eq!(hourly.len(), 24);
            assert_eq!(hourly.iter().map(|h| h.frame_count).sum::<i64>(), 3);
            // t=1000..3000 ms is 1970-01-01 00:00 UTC.
            assert_eq!(hourly[0].frame_count, 3);
        }

        #[test]
        fn prune_by_age_then_budget_fifo() {
            let mut store = SqliteStore::open_in_memory().unwrap();
            let day = 86_400_000i64;
            for i in 0..5 {
                store.insert_frame(&sample_frame(i * day, "frame")).unwrap();
            }
            // now = day 40, retention 30d: frames at day 0..9 are too old
            // (all five, oldest day 4). Use retention 90 to isolate budget:
            let deleted = store.prune(90, 250_000, 40 * day).unwrap();
            // 5 * 100_000 = 500_000 > 250_000: delete 3 oldest -> 200_000.
            assert_eq!(deleted.len(), 3);
            assert!(deleted[0].ends_with("0.webp"));
            assert_eq!(store.totals().unwrap().frame_count, 2);

            let deleted = store.prune(30, u64::MAX, 40 * day).unwrap();
            assert_eq!(deleted.len(), 2);
            assert_eq!(store.totals().unwrap().frame_count, 0);
        }

        #[test]
        fn settings_roundtrip_and_wipe() {
            let mut store = store_with_frames();
            assert!(store.load_settings().unwrap().is_none());
            let settings = Settings {
                capture_interval_secs: 5,
                custom_blacklist: vec!["slack".into()],
                ..Settings::default()
            };
            store.save_settings(&settings).unwrap();
            assert_eq!(store.load_settings().unwrap().unwrap(), settings);

            let paths = store.wipe_all().unwrap();
            assert_eq!(paths.len(), 3);
            assert_eq!(store.totals().unwrap().frame_count, 0);
            assert_eq!(
                store
                    .search("hello", None, None, None, 10, SortOrder::Newest)
                    .unwrap()
                    .total,
                0
            );
        }

        /// Benchmark: 10,000 synthetic Arabic+English frames, timed
        /// searches. Runs in the normal suite (in-memory, bulk insert);
        /// bound is generous to avoid flaky CI, measured values printed.
        #[test]
        fn benchmark_search_10k_frames() {
            let mut store = SqliteStore::open_in_memory().unwrap();
            let apps = ["chrome.exe", "Code.exe", "notepad.exe", "WINWORD.EXE"];
            let frames: Vec<FrameRecord> = (0..10_000i64)
                .map(|i| {
                    let mut f = sample_frame(
                        1_700_000_000_000 + i * 3_000,
                        &format!(
                            "document {i} meeting notes اجتماع الفريق invoice فاتورة \
                             project alpha مرحبا بالعالم budget تقرير شهري item {}",
                            i % 97
                        ),
                    );
                    f.app_process = apps[(i % 4) as usize].into();
                    f.image_rel_path = format!("frames/bench/{i}.webp");
                    f
                })
                .collect();
            let insert_started = std::time::Instant::now();
            store.insert_frames_bulk(&frames).unwrap();
            println!(
                "[bench] bulk insert 10,000 frames: {:.1} ms",
                insert_started.elapsed().as_secs_f64() * 1000.0
            );

            for (label, query) in [
                ("english term", "invoice"),
                ("arabic term", "فاتورة"),
                ("prefix", "meet"),
                ("phrase", "\"مرحبا بالعالم\""),
                ("two-term AND", "budget تقرير"),
                ("rare term", "\"document 9999\""),
            ] {
                let r = store
                    .search(query, None, None, None, 50, SortOrder::Relevance)
                    .unwrap();
                println!(
                    "[bench] search {label} ({query}): {:.2} ms, total={}",
                    r.elapsed_ms, r.total
                );
                assert!(r.total > 0, "{label} should match");
                assert!(
                    r.elapsed_ms < 50.0,
                    "{label} search took {:.2} ms (bound 50 ms)",
                    r.elapsed_ms
                );
            }
        }
    }
}
