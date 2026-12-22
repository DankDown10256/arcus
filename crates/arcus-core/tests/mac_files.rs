//! Files the Mac app wrote load here, and nothing they hold is lost when they are saved again. The fixtures
//! follow CraCore's own (`Tests/CraCoreTests/Fixtures/Model`).

use arcus_core::{Id, Timestamp, archive::ArchivedItem, model::SidebarDocument, session::Session, settings::Settings, store::Store};
use serde_json::Value;

fn id(text: &str) -> Id {
    Id::parse(text).unwrap()
}

fn store(document: &str) -> Store {
    let document: SidebarDocument = serde_json::from_str(document).unwrap();
    Store::new(document, Vec::new(), Session::default(), Settings::default(), Timestamp::now())
}

/// JSON has one kind of number: 1 and 1.0 are the same.
fn plain(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::from(number.as_f64().unwrap()),
        Value::Array(values) => values.into_iter().map(plain).collect(),
        Value::Object(fields) => Value::Object(fields.into_iter().map(|(key, value)| (key, plain(value))).collect()),
        other => other,
    }
}

#[test]
fn a_sidebar_survives_a_round_trip() {
    let source = include_str!("fixtures/sidebar.json");
    let saved = serde_json::to_value(store(source).document()).unwrap();
    assert_eq!(plain(saved), plain(serde_json::from_str(source).unwrap()));
}

#[test]
fn a_splits_panes_and_a_live_folder_show() {
    let store = store(include_str!("fixtures/sidebar.json"));
    let space = store.focused_space();
    let today: Vec<Id> = store.rows(space.today_container_id).iter().map(|row| row.id).collect();
    assert_eq!(today, [id("D0000000-0000-0000-0000-000000000007"), id("D0000000-0000-0000-0000-000000000008")]);
    assert!(store.item(id("D0000000-0000-0000-0000-000000000005")).unwrap().is_live_folder());
}

#[test]
fn closing_a_pane_ends_the_split() {
    let mut store = store(include_str!("fixtures/sidebar.json"));
    let (left, right) = (id("D0000000-0000-0000-0000-000000000007"), id("D0000000-0000-0000-0000-000000000008"));
    store.close(right, false, |_| true, Timestamp::now());
    assert!(store.item(id("D0000000-0000-0000-0000-000000000006")).is_none());
    assert_eq!(store.item(left).unwrap().parent_id, Some(store.focused_space().today_container_id));
    assert!(store.archive().is_empty(), "an empty pane leaves nothing in the archive");
}

/// From before favorites were per space, and with fields that came later left out.
#[test]
fn an_old_sidebar_loads() {
    let store = store(
        r##"{
          "spaceOrder": ["A0000000-0000-0000-0000-000000000001", "A0000000-0000-0000-0000-0000000000FF"],
          "favoritesContainerID": "C0000000-0000-0000-0000-0000000000F0",
          "spaces": [{
            "id": "A0000000-0000-0000-0000-000000000001", "title": "Home", "emoji": "🌱", "theme": {"colors": ["#1C242B", "#3A3660"]},
            "favoritesContainerID": "C0000000-0000-0000-0000-000000000001", "pinnedContainerID": "C0000000-0000-0000-0000-000000000002",
            "todayContainerID": "C0000000-0000-0000-0000-000000000003", "createdAt": "2025-05-01T08:00:00Z"
          }],
          "items": [
            {"id": "C0000000-0000-0000-0000-0000000000F0", "children": ["D0000000-0000-0000-0000-000000000001"], "isUnread": false,
             "createdAt": "2025-05-01T08:00:00Z", "data": {"container": {"_0": {"favorites": {}}}}},
            {"id": "D0000000-0000-0000-0000-000000000001", "parentID": "C0000000-0000-0000-0000-0000000000F0", "children": [], "isUnread": false,
             "createdAt": "2025-05-02T08:00:00Z", "data": {"tab": {"_0": {"url": "https://calendar.example.com/week"}}}}
          ]
        }"##,
    );
    let tab = id("D0000000-0000-0000-0000-000000000001");
    assert_eq!(store.tabs_under(store.focused_space().favorites_container_id), [tab]);
    assert_eq!(store.item(tab).unwrap().tab().unwrap().saved_url, "https://calendar.example.com/week");
    assert_eq!(store.document().space_order.len(), 1);
}

#[test]
fn an_archive_survives_a_round_trip() {
    let source = r#"[{
      "archivedAt": "2026-10-30T08:00:00Z", "reason": "somethingNew", "wasPinned": true, "fromLittleWindow": true,
      "sourceFolderID": "D0000000-0000-0000-0000-000000000002", "sourceIndex": 1,
      "item": {"id": "D0000000-0000-0000-0000-0000000000A2", "title": "Renamed", "children": [], "isUnread": false, "createdAt": "2026-10-29T08:00:00Z",
               "data": {"tab": {"_0": {"url": "https://example.net/x", "savedURL": "https://example.net/", "savedTitle": "X", "muted": false}}}}
    }]"#;
    let archive: Vec<ArchivedItem> = serde_json::from_str(source).unwrap();
    assert_eq!(plain(serde_json::to_value(archive).unwrap()), plain(serde_json::from_str(source).unwrap()));
}
