use super::{
    DateChange, ThumbnailSize, date_change_body, delete_request_body, original_path, thumbnail_path,
};

#[test]
fn date_change_body_sets_or_shifts() {
    let ids = vec!["a".to_string()];
    let set = DateChange::Set {
        date_time: "2024-01-15T19:55:15+05:30".into(),
        time_zone: "Asia/Kolkata".into(),
    };
    assert_eq!(
        date_change_body(&ids, &set),
        serde_json::json!({
            "ids": ["a"],
            "dateTimeOriginal": "2024-01-15T19:55:15+05:30",
            "timeZone": "Asia/Kolkata"
        })
    );
    assert_eq!(
        date_change_body(
            &ids,
            &DateChange::Shift {
                minutes: -90,
                time_zone: None
            }
        ),
        serde_json::json!({ "ids": ["a"], "dateTimeRelative": -90 })
    );
    assert_eq!(
        date_change_body(
            &ids,
            &DateChange::Shift {
                minutes: 0,
                time_zone: Some("Europe/Lisbon".into())
            }
        ),
        serde_json::json!({ "ids": ["a"], "timeZone": "Europe/Lisbon" })
    );
}

#[test]
fn thumbnail_path_adds_edited_only_when_requested() {
    assert_eq!(
        thumbnail_path("a1", ThumbnailSize::Preview, false),
        "/api/assets/a1/thumbnail?size=preview"
    );
    assert_eq!(
        thumbnail_path("a1", ThumbnailSize::Preview, true),
        "/api/assets/a1/thumbnail?size=preview&edited=true"
    );
}

#[test]
fn original_path_adds_edited_only_when_requested() {
    assert_eq!(original_path("a1", false), "/api/assets/a1/original");
    assert_eq!(
        original_path("a1", true),
        "/api/assets/a1/original?edited=true"
    );
}

#[test]
fn delete_body_moves_to_trash_unless_forced() {
    let ids = vec!["a".to_string(), "b".to_string()];
    assert_eq!(
        delete_request_body(&ids, false),
        serde_json::json!({ "ids": ["a", "b"], "force": false })
    );
    assert_eq!(delete_request_body(&ids, true)["force"], true);
}
