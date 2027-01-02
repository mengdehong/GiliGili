#![cfg(feature = "full")]

use std::{io::ErrorKind, path::PathBuf};

#[test]
fn injected_roots_remain_bound_across_store_accesses() {
    let dir = tempfile::tempdir().unwrap();
    let files = dir.path().join("files");
    let cache = dir.path().join("cache");
    let bind = storage::set_roots;
    assert_eq!(
        bind(PathBuf::from("files"), cache.clone()).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        bind(files.clone(), files.clone()).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    bind(files.clone(), cache.clone()).unwrap();
    storage::settings::save(&42).unwrap();
    assert_eq!(storage::settings::load::<u32>().unwrap(), 42);
    assert!(storage::offline::media_root().unwrap().starts_with(files.join("data")));
    assert!(!cache.join("settings").exists());
    bind(files.clone(), cache.clone()).unwrap();
    assert_eq!(bind(files.join("other"), cache).unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(storage::settings::load::<u32>().unwrap(), 42);
}
