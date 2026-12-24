use app_core::history::SearchRecords;
use storage::history::HistoryStore;
use tempfile::tempdir;

#[test]
fn search_history_keeps_distinct_trimmed_terms_in_recency_order()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let store = HistoryStore::open(&path)?;
    assert!(store.search_recording_enabled()?);
    store.record_search("\u{3000}猫\u{00a0}")?;
    store.record_search("Rust")?;
    store.record_search("rust")?;
    store.record_search(" \t猫\n")?;
    store.record_search("\u{3000}\n")?;
    assert_eq!(store.search_history(10)?, ["猫", "rust", "Rust"]);
    assert_eq!(store.search_history(2)?, ["猫", "rust"]);
    assert!(store.search_history(0)?.is_empty());
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.search_history(10)?, ["猫", "rust", "Rust"]);
    reopened.remove_search(" rust ")?;
    assert_eq!(reopened.search_history(10)?, ["猫", "Rust"]);
    reopened.clear_search_history()?;
    assert!(reopened.search_history(10)?.is_empty());
    Ok(())
}

#[test]
fn disabling_search_recording_applies_to_existing_connections_and_persists()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let store = HistoryStore::open(&path)?;
    let other = HistoryStore::open(&path)?;
    other.record_search("first")?;
    store.record_search("latest")?;
    store.set_search_recording_enabled(false)?;
    other.record_search("blocked")?;
    other.record_search("first")?;
    assert_eq!(other.search_history(10)?, ["latest", "first"]);
    drop(other);
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    assert!(!reopened.search_recording_enabled()?);
    reopened.remove_search("latest")?;
    assert_eq!(reopened.search_history(10)?, ["first"]);
    reopened.clear_search_history()?;
    assert!(reopened.search_history(10)?.is_empty());
    reopened.set_search_recording_enabled(true)?;
    reopened.record_search("enabled")?;
    assert_eq!(reopened.search_history(10)?, ["enabled"]);
    Ok(())
}
