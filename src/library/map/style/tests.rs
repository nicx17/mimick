use gtk::gio;
use serde_json::{Value, json};

use super::super::styles::MapStyle;
use super::{
    attribution, bundled_path, bundled_style, cache_id, flatten_text_fonts, keep_main_source,
    markup, merge_tilejson, rejected_layer, remove_layer, rewrite_unsupported, sprite_base,
    sprite_url, strip_unsupported_layers,
};

#[test]
fn tilejson_fills_the_source_without_overriding_it() {
    let mut source = json!({ "type": "vector", "url": "https://t/v1.json", "maxzoom": 12 });
    let tilejson = json!({ "tiles": ["https://t/{z}/{x}/{y}.mvt"], "maxzoom": 15, "name": "x" });
    merge_tilejson(&mut source, &tilejson);
    assert_eq!(
        source,
        json!({ "type": "vector", "tiles": ["https://t/{z}/{x}/{y}.mvt"], "maxzoom": 12 })
    );
}

#[test]
fn every_bundled_theme_builds_a_renderer() {
    gio::resources_register_include!("mimick.gresource").unwrap();
    let labels = MapStyle::ALL.into_iter().filter_map(MapStyle::labels);
    let themes = MapStyle::ALL
        .into_iter()
        .filter_map(MapStyle::themes)
        .flat_map(|(light, dark)| [light, dark])
        .chain(labels.map(str::to_string));
    let stub_tilejson = json!({
        "tiles": ["https://example.invalid/{z}/{x}/{y}.pbf"],
        "minzoom": 0,
        "maxzoom": 14
    });
    for theme in themes {
        let path = bundled_path(&theme);
        let mut style = bundled_style(&path).unwrap();
        keep_main_source(&mut style);
        if let Some(sources) = style.get_mut("sources").and_then(Value::as_object_mut) {
            for source in sources.values_mut() {
                if source.get("url").is_some() {
                    merge_tilejson(source, &stub_tilejson);
                }
            }
        }
        rewrite_unsupported(&mut style);
        flatten_text_fonts(&mut style);
        assert_eq!(parse_without_gtk(&style), Ok(()), "{theme}");
    }
}

fn parse_without_gtk(style: &Value) -> Result<(), String> {
    use glib::translate::{FromGlibPtrFull, ToGlibPtr};
    let json = style.to_string();
    let mut error = std::ptr::null_mut();
    let renderer = unsafe {
        shumate::ffi::shumate_vector_renderer_new(
            c"test".as_ptr(),
            json.as_str().to_glib_none().0,
            &mut error,
        )
    };
    if renderer.is_null() {
        if error.is_null() {
            return Err("shumate_vector_renderer_new returned null without error".to_string());
        }
        let error: glib::Error = unsafe { glib::Error::from_glib_full(error) };
        return Err(error.to_string());
    }
    unsafe { glib::gobject_ffi::g_object_unref(renderer.cast()) };
    Ok(())
}

#[test]
fn only_the_most_used_source_is_kept() {
    let mut style = json!({
        "sources": { "osm": {}, "landcover": {} },
        "layers": [
            { "id": "background", "type": "background" },
            { "id": "forest", "source": "landcover" },
            { "id": "buildings_3d", "type": "fill-extrusion", "source": "osm" },
            { "id": "roads", "source": "osm" },
            { "id": "labels", "source": "osm" }
        ]
    });
    strip_unsupported_layers(&mut style);
    keep_main_source(&mut style);
    assert_eq!(
        style,
        json!({
            "sources": { "osm": {} },
            "layers": [
                { "id": "background", "type": "background" },
                { "id": "roads", "source": "osm" },
                { "id": "labels", "source": "osm" }
            ]
        })
    );
}

#[test]
fn unsupported_operators_become_true() {
    let mut layer = json!({
        "layout": { "text-field": ["case", ["is-supported-script", ["get", "name"]], ["get", "name"], ""] },
        "paint": { "line-width": ["interpolate", ["linear", 1], ["zoom"], 7, 1, 11, 2] }
    });
    rewrite_unsupported(&mut layer);
    assert_eq!(
        layer,
        json!({
            "layout": { "text-field": ["case", true, ["get", "name"], ""] },
            "paint": { "line-width": ["interpolate", ["linear"], ["zoom"], 7, 1, 11, 2] }
        })
    );
}

#[test]
fn attributions_become_markup_with_links() {
    let style = json!({ "sources": {
        "immich": { "attribution": "<a href=\"https://www.openstreetmap.org/copyright\" target=\"_blank\">&copy; OpenStreetMap</a>" },
        "plain": { "tiles": [] }
    } });
    assert_eq!(
        attribution(&style).as_deref(),
        Some("<a href=\"https://www.openstreetmap.org/copyright\">© OpenStreetMap</a>")
    );
    let html = "<a href=\"x?a=1&b=2\">&copy; OSM</a> · <a>CC BY 4.0</a> <b>Tom</b> &amp; <i>Jerry\n <a href=\"y\">open";
    let text = markup(html);
    assert_eq!(
        text,
        "<a href=\"x?a=1&amp;b=2\">© OSM</a> · CC BY 4.0 Tom &amp; Jerry <a href=\"y\">open</a>"
    );
    assert_eq!(attribution(&json!({ "sources": {} })), None);
}

#[test]
fn font_expressions_become_their_fallback_list() {
    let mut style = json!({ "layers": [
        { "id": "city", "layout": { "text-font": ["case", ["<=", ["get", "min_zoom"], 5],
            ["literal", ["Noto Sans Medium"]], ["literal", ["Noto Sans Regular"]]] } },
        { "id": "road", "layout": { "text-font": ["Noto Sans Bold"] } },
        { "id": "odd", "layout": { "text-font": ["case", ["has", "font"], ["get", "font"], ["get", "other"]] } },
        { "id": "fill", "paint": {} }
    ] });
    flatten_text_fonts(&mut style);
    assert_eq!(
        style["layers"][0]["layout"]["text-font"],
        json!(["Noto Sans Regular"])
    );
    assert_eq!(
        style["layers"][1]["layout"]["text-font"],
        json!(["Noto Sans Bold"])
    );
    assert_eq!(style["layers"][2]["layout"], json!({}));
}

#[test]
fn rejected_layers_are_found_and_removed() {
    let error = "layer 'water_label': Unrecognized operator foo";
    assert_eq!(rejected_layer(error), Some("water_label"));
    assert_eq!(rejected_layer("Expected 'tiles' array"), None);
    let mut style = json!({ "layers": [{ "id": "water_label" }, { "id": "roads" }] });
    assert!(remove_layer(&mut style, "water_label"));
    assert!(!remove_layer(&mut style, "water_label"));
    assert_eq!(style, json!({ "layers": [{ "id": "roads" }] }));
}

#[test]
fn sprite_urls_accept_both_style_forms() {
    let single = json!({ "sprite": "https://s/sprites/light" });
    let multi = json!({ "sprite": [{ "id": "base", "url": "https://s/base" }] });
    assert_eq!(
        sprite_base(&single).as_deref(),
        Some("https://s/sprites/light")
    );
    assert_eq!(sprite_base(&multi).as_deref(), Some("https://s/base"));
    assert_eq!(sprite_base(&json!({})), None);
    assert_eq!(
        sprite_url("https://s/a", "@2x", "png"),
        "https://s/a@2x.png"
    );
    assert_eq!(
        sprite_url("https://s/a?key=1", "", "json"),
        "https://s/a.json?key=1"
    );
}

#[test]
fn cache_ids_differ_per_style() {
    assert_ne!(
        cache_id("https://a/light.json"),
        cache_id("https://a/dark.json")
    );
    assert_eq!(cache_id("x").len(), "mimick-".len() + 16);
}
