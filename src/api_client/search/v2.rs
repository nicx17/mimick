//! Immich v3.2+ Search v2 (`filter`, `cursor`, `orderBy`) payload builders and cursor cache.

use serde_json::{Map, Value, json};

use super::super::{ImmichApiClient, MetadataSearchFilters, SortOrder};
use super::TakenRange;

const MAX_CURSOR_CACHE_ENTRIES: usize = 128;

pub(super) fn parse_major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

pub(super) fn is_search_v2_version(version: (u32, u32)) -> bool {
    version >= (3, 2)
}

/// Escape SQL `LIKE` wildcards so literal user queries match as substrings.
fn like_pattern(query: &str) -> String {
    let escaped = query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn date_range(after: Option<&str>, before: Option<&str>) -> Option<Value> {
    let mut obj = Map::new();
    if let Some(after) = after {
        obj.insert("gte".into(), json!(after));
    }
    if let Some(before) = before {
        obj.insert("lte".into(), json!(before));
    }
    (!obj.is_empty()).then_some(Value::Object(obj))
}

fn insert_eq(map: &mut Map<String, Value>, key: &str, value: Value) {
    map.insert(key.into(), json!({ "eq": value }));
}

fn insert_str_eq(map: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        insert_eq(map, key, json!(value));
    }
}

fn insert_bool_eq(map: &mut Map<String, Value>, key: &str, value: Option<bool>) {
    if let Some(value) = value {
        insert_eq(map, key, json!(value));
    }
}

fn insert_ids(map: &mut Map<String, Value>, key: &str, op: &str, ids: Option<&[String]>) {
    if let Some(ids) = ids
        && !ids.is_empty()
    {
        map.insert(key.into(), json!({ op: ids }));
    }
}

fn insert_text_filters(filter: &mut Map<String, Value>, f: &MetadataSearchFilters) {
    if let Some(name) = f.original_file_name.as_deref() {
        filter.insert(
            "originalFileName".into(),
            json!({ "like": like_pattern(name) }),
        );
    }
    if let Some(desc) = f.description.as_deref() {
        filter.insert("description".into(), json!({ "like": like_pattern(desc) }));
    }
    if let Some(ocr) = f.ocr.as_deref() {
        filter.insert("ocr".into(), json!({ "matches": ocr }));
    }
}

fn insert_date_filters(filter: &mut Map<String, Value>, f: &MetadataSearchFilters) {
    if let Some(taken) = date_range(f.taken_after.as_deref(), f.taken_before.as_deref()) {
        filter.insert("takenAt".into(), taken);
    }
    if let Some(created) = date_range(f.created_after.as_deref(), f.created_before.as_deref()) {
        filter.insert("createdAt".into(), created);
    }
    if let Some(updated) = date_range(f.updated_after.as_deref(), f.updated_before.as_deref()) {
        filter.insert("updatedAt".into(), updated);
    }
    if let Some(trashed) = date_range(f.trashed_after.as_deref(), f.trashed_before.as_deref()) {
        filter.insert("trashedAt".into(), trashed);
    } else if f.with_deleted != Some(true) {
        // Search v2 includes trashed assets unless explicitly filtered out.
        insert_eq(filter, "trashedAt", Value::Null);
    }
}

fn insert_flag_filters(filter: &mut Map<String, Value>, f: &MetadataSearchFilters) {
    insert_bool_eq(filter, "isFavorite", f.is_favorite);
    insert_bool_eq(filter, "isMotion", f.is_motion);
    insert_bool_eq(filter, "isEncoded", f.is_encoded);
    insert_bool_eq(filter, "isOffline", f.is_offline);
    if let Some(not_in_album) = f.is_not_in_album {
        insert_eq(filter, "hasAlbums", json!(!not_in_album));
    }
}

fn insert_meta_filters(filter: &mut Map<String, Value>, f: &MetadataSearchFilters) {
    insert_str_eq(filter, "type", f.asset_type.as_deref());
    insert_str_eq(filter, "make", f.make.as_deref());
    insert_str_eq(filter, "model", f.model.as_deref());
    insert_str_eq(filter, "lensModel", f.lens_model.as_deref());
    insert_str_eq(filter, "country", f.country.as_deref());
    insert_str_eq(filter, "state", f.state.as_deref());
    insert_str_eq(filter, "city", f.city.as_deref());
    insert_str_eq(filter, "libraryId", f.library_id.as_deref());
    insert_str_eq(filter, "visibility", f.visibility.as_deref());
    if let Some(rating) = f.rating {
        insert_eq(filter, "rating", json!(rating));
    }
}

/// Convert Mimick's flat search filters into an Immich v3.2+ `SearchFilter` JSON object.
pub(super) fn filters_to_v2(f: &MetadataSearchFilters) -> Value {
    let mut filter = Map::new();
    insert_text_filters(&mut filter, f);
    insert_meta_filters(&mut filter, f);
    insert_flag_filters(&mut filter, f);
    insert_date_filters(&mut filter, f);
    insert_ids(&mut filter, "personIds", "all", f.person_ids.as_deref());
    insert_ids(&mut filter, "tagIds", "all", f.tag_ids.as_deref());
    insert_ids(&mut filter, "albumIds", "any", f.album_ids.as_deref());
    Value::Object(filter)
}

pub(super) fn order_by(order: SortOrder) -> Value {
    json!({ "field": "fileCreatedAt", "direction": order })
}

/// Build a v2 `POST /api/search/metadata` body (without `cursor`).
pub(in crate::api_client) fn metadata_v2_body(f: &MetadataSearchFilters, size: u32) -> Value {
    let mut body = Map::new();
    body.insert("filter".into(), filters_to_v2(f));
    body.insert("size".into(), json!(size.max(1)));
    if let Some(order) = f.order {
        body.insert("orderBy".into(), order_by(order));
    }
    if let Some(v) = f.with_exif {
        body.insert("withExif".into(), json!(v));
    }
    if let Some(v) = f.with_people {
        body.insert("withPeople".into(), json!(v));
    }
    if let Some(v) = f.with_stacked {
        body.insert("withStacked".into(), json!(v));
    }
    Value::Object(body)
}

/// Build a v2 `POST /api/search/smart` body combining semantic `query` and `filter`.
pub(super) fn smart_v2_body(query: &str, f: &MetadataSearchFilters, size: u32) -> Value {
    let mut stripped = f.clone();
    stripped.original_file_name = None;
    stripped.description = None;
    let mut body = Map::new();
    body.insert("query".into(), json!(query));
    body.insert("filter".into(), filters_to_v2(&stripped));
    body.insert("size".into(), json!(size.max(1)));
    if let Some(v) = f.with_exif {
        body.insert("withExif".into(), json!(v));
    }
    Value::Object(body)
}

/// Build a v2 body matching timeline assets with no city assigned.
pub(super) fn missing_location_v2_body(taken: &TakenRange) -> Value {
    let mut filter = Map::new();
    insert_eq(&mut filter, "city", Value::Null);
    insert_eq(&mut filter, "visibility", json!("timeline"));
    insert_eq(&mut filter, "trashedAt", Value::Null);
    if let Some(taken_at) = date_range(taken.after.as_deref(), taken.before.as_deref()) {
        filter.insert("takenAt".into(), taken_at);
    }
    json!({ "filter": Value::Object(filter) })
}

pub(super) fn cursor_key(endpoint: &str, base_body: &Value, page: u32) -> String {
    format!("{endpoint}|{base_body}|p={page}")
}

impl ImmichApiClient {
    /// Resolve cursor for `page` (>1). Returns `Some(cursor)` if cached, `None` on page 1 or miss.
    pub(super) async fn take_search_cursor(
        &self,
        endpoint: &str,
        base_body: &Value,
        page: u32,
    ) -> Option<String> {
        let mut cache = self.search_cursors.lock().await;
        if page <= 1 {
            let prefix = format!("{endpoint}|{base_body}|p=");
            cache.retain(|k, _| !k.starts_with(&prefix));
            return None;
        }
        cache.get(&cursor_key(endpoint, base_body, page)).cloned()
    }

    pub(super) async fn store_search_cursor(
        &self,
        endpoint: &str,
        base_body: &Value,
        next_page: u32,
        cursor: Option<String>,
    ) {
        let mut cache = self.search_cursors.lock().await;
        let key = cursor_key(endpoint, base_body, next_page);
        if let Some(cursor) = cursor {
            if cache.len() >= MAX_CURSOR_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert(key, cursor);
        } else {
            cache.remove(&key);
        }
    }

    /// Execute a paged search using v2 (`filter` + `cursor`) on Immich v3.2+, else `legacy_body`.
    pub(in crate::api_client) async fn fetch_search_paged(
        &self,
        endpoint: &str,
        v2_base: Value,
        legacy_body: Value,
        page: u32,
        context: super::super::errors::RequestContext,
        subject: Option<&str>,
    ) -> Result<(Vec<super::super::LibraryAsset>, bool), String> {
        if self.supports_search_v2().await {
            let cursor = self.take_search_cursor(endpoint, &v2_base, page).await;
            if page <= 1 || cursor.is_some() {
                let mut body = v2_base.clone();
                if let (Some(cursor), Some(obj)) = (cursor, body.as_object_mut()) {
                    obj.insert("cursor".into(), Value::String(cursor));
                }
                let response = self
                    .fetch_search_response(endpoint, body, context, subject)
                    .await?;
                let next_cursor = response.assets.next_cursor;
                let has_more = next_cursor.is_some();
                self.store_search_cursor(endpoint, &v2_base, page.saturating_add(1), next_cursor)
                    .await;
                return Ok((response.assets.items, has_more));
            }
        }
        self.fetch_search_assets(endpoint, legacy_body, context, subject)
            .await
    }
}

pub(super) fn missing_location_legacy_body(taken: &TakenRange) -> Value {
    let mut body = json!({ "city": null, "visibility": "timeline" });
    if let Some(obj) = body.as_object_mut() {
        if let Some(after) = &taken.after {
            obj.insert("takenAfter".into(), json!(after));
        }
        if let Some(before) = &taken.before {
            obj.insert("takenBefore".into(), json!(before));
        }
    }
    body
}

pub(super) fn large_assets_query(size: u32, min_bytes: u64, asset_type: Option<&str>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("size", &size.max(1).to_string());
    if min_bytes > 0 {
        query.append_pair("minFileSize", &min_bytes.to_string());
    }
    if let Some(asset_type) = asset_type {
        query.append_pair("type", asset_type);
    }
    query.finish()
}

pub(super) fn statistics_can_count(filters: &MetadataSearchFilters) -> bool {
    filters.original_file_name.is_none() && filters.with_deleted != Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_immich_version_for_search_v2_gate() {
        assert_eq!(parse_major_minor("v3.2.0"), Some((3, 2)));
        assert_eq!(parse_major_minor("4.0.0"), Some((4, 0)));
        assert_eq!(parse_major_minor("bad"), None);
        assert!(!is_search_v2_version((3, 0)));
        assert!(!is_search_v2_version((3, 1)));
        assert!(is_search_v2_version((3, 2)));
        assert!(is_search_v2_version((4, 0)));
    }

    #[test]
    fn translates_filters_to_v2_search_filter() {
        let f = MetadataSearchFilters {
            original_file_name: Some("IMG_100%".into()),
            ocr: Some("receipt".into()),
            asset_type: Some("IMAGE".into()),
            taken_after: Some("2025-01-01T00:00:00.000Z".into()),
            is_not_in_album: Some(true),
            person_ids: Some(vec!["p1".into()]),
            album_ids: Some(vec!["a1".into()]),
            order: Some(SortOrder::Asc),
            with_stacked: Some(true),
            ..Default::default()
        };
        let body = metadata_v2_body(&f, 50);
        assert_eq!(body["size"], 50);
        assert_eq!(body["withStacked"], true);
        assert_eq!(
            body["orderBy"],
            json!({"field": "fileCreatedAt", "direction": "asc"})
        );
        assert_eq!(body["filter"]["originalFileName"]["like"], "%IMG\\_100\\%%");
        assert_eq!(body["filter"]["ocr"]["matches"], "receipt");
        assert_eq!(body["filter"]["type"]["eq"], "IMAGE");
        assert_eq!(body["filter"]["hasAlbums"]["eq"], false);
        assert_eq!(body["filter"]["trashedAt"]["eq"], Value::Null);
        assert_eq!(body["filter"]["takenAt"]["gte"], "2025-01-01T00:00:00.000Z");
        assert_eq!(body["filter"]["personIds"]["all"], json!(["p1"]));
        assert_eq!(body["filter"]["albumIds"]["any"], json!(["a1"]));
    }

    #[test]
    fn trash_and_with_deleted_map_trashed_at_properly() {
        let with_deleted = MetadataSearchFilters {
            with_deleted: Some(true),
            ..Default::default()
        };
        assert!(filters_to_v2(&with_deleted).get("trashedAt").is_none());
        let trash = MetadataSearchFilters {
            with_deleted: Some(true),
            trashed_after: Some("1970-01-01T00:00:00.000Z".into()),
            ..Default::default()
        };
        assert_eq!(
            filters_to_v2(&trash)["trashedAt"],
            json!({"gte": "1970-01-01T00:00:00.000Z"})
        );
    }

    #[test]
    fn smart_v2_strips_metadata_only_text_fields() {
        let f = MetadataSearchFilters {
            original_file_name: Some("DSC".into()),
            description: Some("sunset".into()),
            is_favorite: Some(true),
            ..Default::default()
        };
        let body = smart_v2_body("beach", &f, 25);
        assert_eq!(body["query"], "beach");
        assert_eq!(body["size"], 25);
        assert!(body["filter"].get("originalFileName").is_none());
        assert!(body["filter"].get("description").is_none());
        assert_eq!(body["filter"]["isFavorite"]["eq"], true);
    }
}
