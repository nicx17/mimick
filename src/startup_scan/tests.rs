use super::{
    ScanCandidate, effective_album_name, enumerate_candidates, hash_to_task, prepare_candidates,
};
use crate::api_client::ImmichApiClient;
use crate::config::{FolderRules, StartupCatchupMode, WatchPathEntry};
use crate::monitor::is_supported_media_path;
use crate::state_manager::AppState;
use crate::sync_index::{ShardedSyncIndex, SyncTarget};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn test_supported_media_path_filter() {
    assert!(is_supported_media_path(&PathBuf::from("image.avif")));
    assert!(is_supported_media_path(&PathBuf::from("image.jpg")));
    assert!(is_supported_media_path(&PathBuf::from("movie.mkv")));
    assert!(is_supported_media_path(&PathBuf::from("movie.mp4")));
    assert!(!is_supported_media_path(&PathBuf::from("notes.txt")));
}

#[test]
fn library_only_entry_has_no_effective_album_name() {
    let entry = WatchPathEntry::WithConfig {
        path: "/home/user/Camera".into(),
        album_id: None,
        album_name: None,
        rules: FolderRules::default(),
    };

    assert_eq!(
        effective_album_name(&entry, std::path::Path::new("/home/user/Camera/photo.jpg")),
        None
    );
}

#[tokio::test]
async fn library_only_startup_task_skips_album_association() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    std::fs::write(&path, b"photo").unwrap();

    let task = hash_to_task(
        path.to_string_lossy().into_owned(),
        dir.path().to_string_lossy().into_owned(),
        None,
        None,
        false,
        Some("checksum".into()),
        false,
    )
    .await
    .unwrap();

    assert!(task.skip_album);
    assert_eq!(task.album_id, None);
    assert_eq!(task.album_name, None);
}

#[cfg(unix)]
#[test]
fn enumerate_candidates_skips_symlink_directory_cycles() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let photo = sub.join("photo.jpg");
    std::fs::write(&photo, b"jpeg-bytes").unwrap();
    std::os::unix::fs::symlink(dir.path(), sub.join("loop_root")).unwrap();
    std::os::unix::fs::symlink(&sub, sub.join("loop_self")).unwrap();

    let entry = WatchPathEntry::Simple(dir.path().to_string_lossy().into_owned());
    let shared_state = Arc::new(Mutex::new(AppState::default()));
    let (candidates, seen, skipped, errors) = enumerate_candidates(
        &[entry],
        StartupCatchupMode::Full,
        0.0,
        &shared_state,
        false,
    );

    assert_eq!(candidates.len(), 1);
    assert_eq!(seen.len(), 1);
    assert_eq!(skipped, 0);
    assert_eq!(errors, 0);
}

fn test_candidate(path: &std::path::Path, watch: &str, album: &str) -> ScanCandidate {
    ScanCandidate {
        path: path.to_string_lossy().into_owned(),
        watch_path: watch.to_string(),
        album_name: Some(album.to_string()),
        sidecar_enabled: false,
    }
}

#[tokio::test]
async fn offline_prepare_candidates_skips_synced_and_queues_new_without_rpc() {
    let dir = tempfile::tempdir().unwrap();
    let synced_path = dir.path().join("synced.jpg");
    let new_path = dir.path().join("new.jpg");
    std::fs::write(&synced_path, b"synced").unwrap();
    std::fs::write(&new_path, b"new").unwrap();

    let sync_index = Arc::new(ShardedSyncIndex::for_test(dir.path()));
    let target = SyncTarget {
        album_name: Some("Trips".into()),
        album_id: Some("alb-1".into()),
    };
    sync_index
        .record_synced(&synced_path.to_string_lossy(), "sha1-synced", &target)
        .unwrap();

    let api = Arc::new(ImmichApiClient::new(
        "http://127.0.0.1:1".into(),
        String::new(),
        "k".into(),
        Vec::new(),
    ));
    let cache = Arc::new(Mutex::new(HashMap::new()));
    let watch = dir.path().to_string_lossy().into_owned();
    let candidates = vec![
        test_candidate(&synced_path, &watch, "Trips"),
        test_candidate(&new_path, &watch, "Trips"),
    ];

    let (prepared, skipped, errors) =
        prepare_candidates(candidates, &sync_index, &api, &cache, false).await;

    assert_eq!((skipped, errors, prepared.len()), (1, 0, 1));
    assert_eq!(prepared[0].album_name.as_deref(), Some("Trips"));
    assert_eq!(prepared[0].album_id, None);
    assert!(!prepared[0].skip_album);
}
