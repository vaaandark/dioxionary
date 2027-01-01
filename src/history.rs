//! History query and addition using [sqlite](https://sqlite.org/index.html).
use anyhow::{Context, Result};
use chrono::Utc;
use dirs::{cache_dir, data_local_dir};
use prettytable::{Attr, Cell, Row, Table};
use rusqlite::Connection;
use std::fs::{self, create_dir_all};
use std::path::PathBuf;

use crate::dict::DifficultyLevel;

/// Allowed difficulty levels of a word.
pub static ALLOWED_DIFFICULTY_LEVELS: [&str; 7] =
    ["CET4", "CET6", "TOEFL", "IELTS", "GMAT", "GRE", "SAT"];

fn ensure_history_db_path_in(
    data_root: PathBuf,
    legacy_cache_root: Option<PathBuf>,
) -> Result<PathBuf> {
    let data_dir = data_root.join("dioxionary");
    if !data_dir.exists() {
        create_dir_all(&data_dir)
            .with_context(|| format!("Failed to create directory {:?}", data_dir))?;
    }
    let db_path = data_dir.join("dioxionary.db");

    if !db_path.exists() {
        if let Some(cache_root) = legacy_cache_root {
            let legacy_path = cache_root.join("dioxionary").join("dioxionary.db");
            if legacy_path.is_file()
                && legacy_path != db_path
                && fs::rename(&legacy_path, &db_path).is_err()
            {
                fs::copy(&legacy_path, &db_path).with_context(|| {
                    format!(
                        "Failed to migrate history database from {:?} to {:?}",
                        legacy_path, db_path
                    )
                })?;
                let _ = fs::remove_file(&legacy_path);
            }
        }
    }

    Ok(db_path)
}

/// Check and generate data directory path for history database.
fn ensure_data_directory() -> Result<PathBuf> {
    let data_root = data_local_dir().with_context(|| "Couldn't find local data directory")?;
    ensure_history_db_path_in(data_root, cache_dir())
}

/// Insert history record.
pub fn insert_history_record(word: &str, difficulty_levels: Vec<DifficultyLevel>) -> Result<()> {
    let date = Utc::now().timestamp();

    let path = ensure_data_directory()?;

    let conn = Connection::open(path)?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS HISTORY (
        WORD TEXT PRIMARY KEY,
        DATE INTEGER NOT NULL,
        CET4 INTEGER,
        CET6 INTEGER,
        TOEFL INTEGER,
        IELTS INTEGER,
        GMAT INTEGER,
        GRE INTEGER,
        SAT INTEGER
        )",
        (), // empty list of parameters.
    )?;

    conn.execute(
        "INSERT OR IGNORE INTO HISTORY (word, date) VALUES (?1, ?2)",
        (word, date),
    )?;

    difficulty_levels.iter().for_each(|x| {
        if ALLOWED_DIFFICULTY_LEVELS.contains(&x.as_str()) {
            let sql = format!("UPDATE HISTORY SET {} = 1 WHERE WORD = '{}'", x, word);
            conn.execute(sql.as_str(), ()).unwrap();
        }
    });

    Ok(())
}

/// List sorted or not history of a word difficulty level or all levels.
///
/// The output will be like:
/// txt
/// +------+------+-------+-------+------+-----+-----+
/// | CET4 | CET6 | TOEFL | IELTS | GMAT | GRE | SAT |
/// +------+------+-------+-------+------+-----+-----+
/// | 220  | 305  | 207   | 203   | 142  | 242 | 126 |
/// +------+------+-------+-------+------+-----+-----+
///
pub fn list_history_records(
    difficulty_level: Option<DifficultyLevel>,
    sort_alphabetically: bool,
    format_as_table: bool,
    max_column: usize,
) -> Result<()> {
    let path = ensure_data_directory()?;

    let mut stmt = "SELECT WORD, DATE FROM HISTORY".to_string();

    if let Some(level) = difficulty_level {
        if ALLOWED_DIFFICULTY_LEVELS.contains(&level.as_str()) {
            stmt.push_str(format!(" WHERE {} = 1", level).as_str())
        }
    }

    let conn = Connection::open(path)?;

    let mut stmt = conn.prepare(&stmt)?;
    let word_iter = stmt.query_map([], |row| row.get(0) as rusqlite::Result<String>)?;

    let mut words: Vec<String> = word_iter.filter_map(|x| x.ok()).collect();

    if sort_alphabetically {
        words.sort();
    }

    if format_as_table {
        let mut table = Table::new();
        words.chunks(max_column).for_each(|x| {
            table.add_row(x.iter().map(|x| Cell::new(x)).collect());
        });
        table.printstd();
    } else {
        words.into_iter().for_each(|x| {
            println!("{}", x);
        });
    }

    Ok(())
}

/// Count history of a word difficulty level or all levels.
pub fn count_history_records() -> Result<()> {
    let path = ensure_data_directory()?;

    let conn = Connection::open(path)?;

    let header: Row = ALLOWED_DIFFICULTY_LEVELS
        .into_iter()
        .map(|x| Cell::new(x).with_style(Attr::Bold))
        .collect();

    let mut table: Table = Table::new();
    table.add_row(header);

    let body: Row = ALLOWED_DIFFICULTY_LEVELS
        .into_iter()
        .map(|x| {
            let stmt = format!("SELECT COUNT(*) FROM HISTORY WHERE {} = 1", x);
            let mut stmt = conn.prepare(&stmt).unwrap();
            let res = stmt.query_row([], |row| row.get(0) as rusqlite::Result<i32>);
            Cell::new(&res.unwrap().to_string())
        })
        .collect();

    table.add_row(body);

    table.printstd();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "dioxionary-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ))
    }

    #[test]
    fn test_history_db_uses_data_local_dir() {
        let temp_root = unique_temp_dir("data-dir");
        let data_root = temp_root.join("share");
        let cache_root = temp_root.join("cache");

        let db_path = ensure_history_db_path_in(data_root.clone(), Some(cache_root))
            .expect("resolve history db path");
        assert_eq!(db_path, data_root.join("dioxionary").join("dioxionary.db"));
        assert!(data_root.join("dioxionary").is_dir());

        let _ = fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn test_ensure_data_directory_matches_dirs_data_local_dir() {
        let db_path = ensure_data_directory().expect("resolve default data directory");
        let expected = data_local_dir()
            .expect("data_local_dir")
            .join("dioxionary")
            .join("dioxionary.db");
        assert_eq!(db_path, expected);
    }

    #[test]
    fn test_history_db_migrates_legacy_cache_file() {
        let temp_root = unique_temp_dir("migrate");
        let data_root = temp_root.join("share");
        let cache_root = temp_root.join("cache");
        let legacy_dir = cache_root.join("dioxionary");
        create_dir_all(&legacy_dir).unwrap();
        let legacy_db = legacy_dir.join("dioxionary.db");
        fs::write(&legacy_db, b"legacy-history-bytes").unwrap();

        let db_path = ensure_history_db_path_in(data_root.clone(), Some(cache_root))
            .expect("migrate legacy db");
        assert_eq!(db_path, data_root.join("dioxionary").join("dioxionary.db"));
        assert_eq!(fs::read(&db_path).unwrap(), b"legacy-history-bytes");
        assert!(!legacy_db.exists());

        let _ = fs::remove_dir_all(&temp_root);
    }
}
