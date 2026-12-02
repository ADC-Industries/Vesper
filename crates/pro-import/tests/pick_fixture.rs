//! A synthetic ProPresenter data folder (made here: two songs in a library folder), imported
//! and picked from as Oriel's ProPresenter import does: the catalog lists the library and its
//! songs, the closure of one song holds it and its library, and a second import of the same
//! folder gives the same IDs (what re-imports compare by).

use std::collections::HashSet;

use pro_import::pb::rv::data as pp;
use pro_import::pick;
use prost::Message as _;

fn song(uuid: &str, name: &str) -> Vec<u8> {
    pp::Presentation {
        uuid: Some(pp::Uuid {
            string: uuid.into(),
        }),
        name: name.into(),
        category: "Made-up category".into(),
        ..Default::default()
    }
    .encode_to_vec()
}

#[test]
fn a_synthetic_library_is_listed_picked_and_imported_with_stable_ids() {
    let dir = std::env::temp_dir().join(format!("pro-import-pick-fixture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lib = dir.join("Libraries").join("Made-up Songs");
    std::fs::create_dir_all(&lib).unwrap();
    let a = "0F6D3C55-6F7B-4E8F-9B5A-1C2D3E4F5A6B";
    let b = "1A2B3C4D-5E6F-4A7B-8C9D-0E1F2A3B4C5D";
    std::fs::write(lib.join("Paper Lanterns.pro"), song(a, "Paper Lanterns")).unwrap();
    std::fs::write(lib.join("Quiet Harbour.pro"), song(b, "Quiet Harbour")).unwrap();

    let bundle = pro_import::import_backup(&dir);
    assert!(
        bundle.report.parse_failures.is_empty(),
        "{:?}",
        bundle.report.parse_failures
    );
    assert_eq!(bundle.presentations.len(), 2);

    let sections = pick::catalog(&bundle);
    let libs = sections.iter().find(|s| s.key == "libraries").unwrap();
    let names: Vec<&str> = libs.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["Made-up Songs", "Paper Lanterns", "Quiet Harbour"]);
    assert!(!libs.config);

    // The program's UUID is the presentation's ID.
    let id: uuid::Uuid = a.to_lowercase().parse().unwrap();
    assert!(bundle.presentations.iter().any(|p| p.id.0 == id));
    let docs = pick::closure(&bundle, &HashSet::from([id]));
    let kinds: Vec<model::DocumentKind> = docs.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        [
            model::DocumentKind::Library,
            model::DocumentKind::Presentation
        ]
    );
    assert_eq!(pick::library_name(&bundle, &dir), "Made-up Songs");

    // A second import of the same folder: the same IDs and the same documents.
    let again = pro_import::import_backup(&dir);
    let ids = |b: &pro_import::ImportBundle| -> Vec<String> {
        b.presentations
            .iter()
            .map(|p| p.id.0.to_string())
            .chain(b.libraries.iter().map(|l| l.id.0.to_string()))
            .collect()
    };
    assert_eq!(ids(&bundle), ids(&again));
    assert_eq!(
        serde_json::to_value(&bundle.presentations).unwrap(),
        serde_json::to_value(&again.presentations).unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
