use super::{FixedLocation, FolderLocationMode, FolderRules, ResolvedFolderLocation};

#[test]
fn test_folder_location_rules_defaults_and_resolution() {
    let default_rules = FolderRules::default();
    assert_eq!(default_rules.location_mode, FolderLocationMode::Disabled);
    assert!(default_rules.fixed_location.is_none());
    assert!(!default_rules.overwrite_existing_location);
    assert_eq!(
        default_rules.resolve_location(true),
        ResolvedFolderLocation::None
    );

    let device_rules = FolderRules {
        location_mode: FolderLocationMode::Device,
        overwrite_existing_location: false,
        ..FolderRules::default()
    };
    assert_eq!(
        device_rules.resolve_location(false),
        ResolvedFolderLocation::None
    );
    assert_eq!(
        device_rules.resolve_location(true),
        ResolvedFolderLocation::Device {
            overwrite_existing: false
        }
    );

    let fixed = FixedLocation::new(35.6762, 139.6503, Some("Tokyo".into())).unwrap();
    let mut fixed_rules = FolderRules {
        location_mode: FolderLocationMode::Fixed,
        fixed_location: Some(fixed.clone()),
        overwrite_existing_location: true,
        ..FolderRules::default()
    };
    assert_eq!(
        fixed_rules.resolve_location(false),
        ResolvedFolderLocation::Fixed {
            latitude: 35.6762,
            longitude: 139.6503,
            overwrite_existing: true,
        }
    );
    // Switching to library-only uploads preserves location settings.
    fixed_rules.restrict_to_library_uploads();
    assert_eq!(fixed_rules.location_mode, FolderLocationMode::Fixed);
    assert_eq!(fixed_rules.fixed_location, Some(fixed));
}

#[test]
fn test_fixed_location_validation_and_display() {
    assert!(FixedLocation::new(91.0, 0.0, None).is_none());
    assert!(FixedLocation::new(0.0, 181.0, None).is_none());
    assert!(FixedLocation::new(f64::NAN, 0.0, None).is_none());

    let named = FixedLocation::new(48.8566, 2.3522, Some("Paris".into())).unwrap();
    assert_eq!(named.display(), "Paris (48.856600, 2.352200)");
    let unnamed = FixedLocation::new(48.8566, 2.3522, Some("  ".into())).unwrap();
    assert_eq!(unnamed.display(), "48.856600, 2.352200");
}
