use super::{Account, LibraryAlbum, Person, Session, UserSummary, is_method_fallback_status};

#[test]
fn method_fallback_matches_only_404_and_405() {
    assert!(is_method_fallback_status("HTTP 404 Not Found"));
    assert!(is_method_fallback_status("HTTP 405 Method Not Allowed"));
    assert!(!is_method_fallback_status("HTTP 400 Bad Request"));
    assert!(!is_method_fallback_status("HTTP 401 Unauthorized"));
    assert!(!is_method_fallback_status("HTTP 500 Internal Server Error"));
}

#[test]
fn v4_nullable_string_fields_deserialize_as_empty() {
    let album: LibraryAlbum = serde_json::from_value(serde_json::json!({
        "id": "a1",
        "albumName": "Trip",
        "assetCount": 0,
        "albumThumbnailAssetId": null,
        "createdAt": "2026-01-01T00:00:00.000Z",
        "updatedAt": "2026-01-01T00:00:00.000Z",
        "description": null,
        "albumUsers": [{ "role": "owner", "user": { "id": "u1", "name": null, "email": "a@b.c" } }]
    }))
    .unwrap();
    assert_eq!(album.description, "");
    assert_eq!(album.album_users[0].user.name, "");

    let user: UserSummary =
        serde_json::from_value(serde_json::json!({ "id": "u1", "name": null, "email": "a@b.c" }))
            .unwrap();
    assert_eq!(user.name, "");

    let person: Person =
        serde_json::from_value(serde_json::json!({ "id": "p1", "name": null })).unwrap();
    assert_eq!(person.name, "");

    let account: Account = serde_json::from_value(serde_json::json!({
        "id": "u1",
        "name": null,
        "email": "a@b.c",
        "profileImagePath": null
    }))
    .unwrap();
    assert_eq!(account.name, "");
    assert_eq!(account.profile_image_path, "");

    let session: Session = serde_json::from_value(serde_json::json!({
        "id": "s1",
        "deviceOS": null,
        "deviceType": null
    }))
    .unwrap();
    assert_eq!(session.device_os, "");
    assert_eq!(session.device_type, "");
}
