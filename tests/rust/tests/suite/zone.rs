//! The machine's time zone (`devbox_core::zone`), the one reader of it: every time devbox shows a
//! person is in it, with the zone's name (Y of QA pass 3: times were in UTC, unmarked or not).

use devbox_core::fake::FakeSystem;
use devbox_core::zone::{Zone, sleeps_at};

fn new_york() -> FakeSystem {
    let system = FakeSystem::new();
    system.put("/etc/timezone", "America/New_York\n");
    let data = std::fs::read(devbox_tests::repo("tests/fixtures/zone/New_York")).unwrap();
    system.put("/usr/share/zoneinfo/America/New_York", data);
    system
}

/// 2026-12-14 22:01 UTC, a winter evening.
const WINTER: i64 = 1_797_285_660;

#[test]
fn a_time_is_shown_in_the_machines_zone_with_its_name() {
    let zone = Zone::load(&new_york());
    assert_eq!(zone.clock(WINTER), "17:01 EST");
    assert_eq!(zone.stamp(WINTER), "2026-12-14 17:01 EST");
    // Summer: the other offset and name, from the same file.
    assert_eq!(zone.clock(WINTER - 180 * 86_400), "18:01 EDT");
}

#[test]
fn near_says_today_yesterday_and_tomorrow_by_the_local_day() {
    let zone = Zone::load(&new_york());
    assert_eq!(zone.near(WINTER, WINTER), "17:01 EST");
    assert_eq!(zone.near(WINTER - 86_400, WINTER), "yesterday 17:01 EST");
    assert_eq!(zone.near(WINTER + 86_400, WINTER), "tomorrow 17:01 EST");
    assert_eq!(zone.near(WINTER + 3 * 86_400, WINTER), "2026-12-17 17:01 EST");
    // 22:01 UTC is still today in New York, though tomorrow in UTC two hours on.
    assert_eq!(zone.near(WINTER + 7200, WINTER), "19:01 EST");
}

#[test]
fn without_a_zone_it_is_utc_and_says_so() {
    let zone = Zone::load(&FakeSystem::new());
    assert_eq!(zone.clock(WINTER), "22:01 UTC");
    assert_eq!(
        sleeps_at(&zone, WINTER, 5),
        "it sleeps at 22:01 UTC (in 5 min), unless you type, an agent works or a program runs"
    );
}
