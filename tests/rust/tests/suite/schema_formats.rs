//! Every string format the config files use, against `tests/fixtures/schema/formats.json`,
//! which the Go tests read too, so both parsers accept and refuse the same values.

use std::collections::BTreeMap;

use devbox_core::config;
use serde::Deserialize;

#[derive(Deserialize)]
struct Cases {
    valid: Vec<String>,
    invalid: Vec<String>,
}

#[test]
fn formats() {
    let fixture: BTreeMap<String, Cases> =
        serde_json::from_str(&devbox_tests::read("tests/fixtures/schema/formats.json")).unwrap();
    let names = config::format_names();
    assert!(names.len() >= 10, "formats: {names:?}");
    for name in names {
        let cases =
            fixture.get(name).unwrap_or_else(|| panic!("{name} has no cases in formats.json"));
        for value in &cases.valid {
            assert_eq!(config::format_accepts(name, value), Some(true), "{name}: {value:?}");
        }
        for value in &cases.invalid {
            assert_eq!(
                config::format_accepts(name, value),
                Some(false),
                "{name}: {value:?} should be invalid"
            );
        }
    }
    assert_eq!(config::format_accepts("postcode", "x"), None);
}
