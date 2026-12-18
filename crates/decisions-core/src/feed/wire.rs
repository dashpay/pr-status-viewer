//! Pins the JSON of a page of the feed, written exactly as the fixture
//! file shows it. A change to a field's name, order or form fails here
//! first. The fixture is also the example a tool that reads the feed is
//! written against: `docs/feed.md` shows it.
//!
//! The page is built from records made through the rules (see
//! [`super::testing`]), so the fixture is always a page the register can
//! answer with.

use pretty_assertions::assert_eq;

use super::testing::{records, today};
use super::*;

const FEED_JSON: &str = include_str!("../../tests/fixtures/feed.json");

fn example() -> FeedPage {
    let (decisions, questions, expectations, epics) = records();
    let world = RoadmapWorld::new(&decisions, &questions, &expectations);
    let filter = FeedFilter::of(&ReadFeedQuery::default()).unwrap();
    let all = items(&world, &epics, &filter, today());
    let (items, next) = page(all, None, 50);
    assert_eq!(next, None);
    FeedPage {
        version: FEED_VERSION,
        generated_at: today(),
        items,
        next_cursor: None,
    }
    .with_web("https://decisions.example.org")
}

fn pretty(page: &FeedPage) -> String {
    let mut text = serde_json::to_string_pretty(page).unwrap();
    text.push('\n');
    text
}

#[test]
fn should_write_a_page_exactly_as_the_fixture_shows() {
    assert_eq!(pretty(&example()), FEED_JSON);
}

#[test]
fn should_read_the_feed_fixture_back_unchanged() {
    let read: FeedPage = serde_json::from_str(FEED_JSON).unwrap();
    assert_eq!(read, example());
}

#[test]
fn should_write_keys_in_lower_case_times_in_utc_and_targets_tagged_by_kind() {
    let json: serde_json::Value = serde_json::from_str(FEED_JSON).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["generatedAt"], "2026-12-20T12:00:00Z");
    assert_eq!(json["nextCursor"], serde_json::Value::Null);
    let ids: Vec<&str> = json["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert_eq!(ids, ["D-35", "D-36", "Q-3", "Q-4", "E-7"]);
    let d35 = &json["items"][0];
    assert_eq!(d35["kind"], "decision");
    assert_eq!(d35["status"], "needsYou");
    assert_eq!(d35["waitsOn"], "petra");
    assert_eq!(d35["dueOn"], "2026-12-19");
    assert_eq!(d35["project"], "dashpay/platform");
    assert_eq!(d35["url"], "https://decisions.example.org/#/d/D-35");
    assert_eq!(
        d35["blocks"][0],
        serde_json::json!({
            "kind": "epicIssue",
            "repo": "dashpay/platform",
            "number": 7020,
            "key": "dashpay/platform#7020",
            "url": "https://github.com/dashpay/platform/issues/7020"
        })
    );
    assert_eq!(d35["epics"][0]["id"], "R-3");
    assert_eq!(d35["epics"][0]["issue"]["key"], "dashpay/platform#7020");
    // What a decision's answer noted stays on its page.
    assert!(!FEED_JSON.contains("Kept out of the feed."));
    // Nothing of a thread reaches the feed.
    assert!(!FEED_JSON.contains("t-waiting"));
    assert!(!FEED_JSON.contains("L-4"));
}
