//! The same-name starter route's label check: a seat label must not show a
//! collector number. Every verdict is Python's `re.search(r"\b(?:ST|FA)-\d{3}\b",
//! label)` on the same label.
use baseball_tools::names::collector_number;

#[test]
fn a_collector_number_is_found_as_pythons_pattern_finds_it() {
    for (label, found) in [
        ("Inspect Rookie Natural", false),
        ("Inspect ST-004 Rookie Natural", true),
        ("Rookie Natural (FA-061)", true),
        ("XST-004", false),
        ("ST-0045", false),
        ("ST-04", false),
        ("_FA-123", false),
        ("FA-123_", false),
        ("FA-123x", false),
        ("a FA-123.", true),
        ("ST-٠٠٤", true),
        ("Send FA-12 3", false),
        ("é ST-004", true),
        ("ST-004é", false),
        ("ST-00²", false),
        ("ST-ⅠⅡⅢ", false),
        ("FA-𝟎𝟏𝟐", true),
    ] {
        assert_eq!(collector_number(label), found, "{label}");
    }
}
