//! Bundled player discovery: an app-bundled `mpv` must win over system binaries.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::time::{SystemTime, UNIX_EPOCH};

use vesper_playback::mpv::{find_mpv, mpv_source, set_bundled_mpv_dirs};

#[test]
fn bundled_mpv_is_preferred_over_system() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vesper-bundled-mpv-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bundled = dir.join("mpv");
    std::fs::write(&bundled, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&bundled, std::fs::Permissions::from_mode(0o755)).unwrap();

    set_bundled_mpv_dirs(vec![dir.join("does-not-exist"), dir.clone()]);

    let found = find_mpv().expect("bundled mpv should be found");
    assert_eq!(found, bundled);
    let source = mpv_source().expect("source string");
    assert!(source.starts_with("bundled: "), "unexpected source: {source}");

    let _ = std::fs::remove_dir_all(&dir);
}
