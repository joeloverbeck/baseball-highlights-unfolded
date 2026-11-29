use serde::Deserialize;
use std::collections::HashMap;

const LEDGER: &str = include_str!("../docs/foundation/card-content.csv");
// Keep the approved donor and artwork source independent of the ledger under test.
const PROXIES: [(&str, &str, &str); 8] = [
    ("ST-003", "ST-004", "proxy:ST-004"),
    ("ST-009", "ST-010", "proxy:ST-010"),
    ("ST-019", "ST-018", "present:photograph"),
    ("ST-024", "ST-025", "present:photograph"),
    ("ST-034", "ST-033", "present:photograph"),
    ("ST-039", "ST-040", "present:photograph"),
    ("ST-048", "ST-049", "proxy:ST-049"),
    ("ST-055", "ST-054", "present:licensed-app"),
];

#[derive(Deserialize)]
struct LedgerRow {
    identity: String,
    tts_id: String,
    instances: String,
    art: String,
}

fn load_ledger() -> HashMap<String, Vec<LedgerRow>> {
    let mut ledger = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(LEDGER.as_bytes());
    let mut cards: HashMap<String, Vec<LedgerRow>> = HashMap::new();
    for row in ledger.deserialize::<LedgerRow>() {
        let row = row.expect("read identity, Workshop ID, instance count, and art from the ledger");
        cards.entry(row.identity.clone()).or_default().push(row);
    }
    cards
}

fn check_present(rows: &[LedgerRow], identity: &str) {
    assert!(!rows.is_empty(), "{identity} is missing a source");
    for row in rows {
        assert_eq!(row.art, "present", "{identity} artwork");
        assert!(
            !row.tts_id.is_empty() && row.tts_id.bytes().all(|byte| byte.is_ascii_digit()),
            "{identity} has an invalid Workshop ID: {:?}",
            row.tts_id
        );
        assert!(
            row.instances
                .trim()
                .parse::<u64>()
                .is_ok_and(|count| count > 0),
            "{identity} has an invalid source instance count: {:?}",
            row.instances
        );
    }
}

#[test]
fn four_starting_rosters() {
    let cards = load_ledger();
    for serial in 1..=60 {
        let identity = format!("ST-{serial:03}");
        let rows = cards.get(&identity).map(Vec::as_slice).unwrap_or_default();
        if let Some(&(_, donor, art)) = PROXIES.iter().find(|&&(proxy, ..)| proxy == identity) {
            let [row] = rows else {
                panic!("{identity} must have exactly one proxy row");
            };
            assert_eq!(row.art, art, "{identity} artwork");
            assert_eq!(
                row.tts_id, "",
                "{identity} must leave its Workshop ID empty"
            );
            assert_eq!(
                row.instances, "",
                "{identity} must leave its source instance count empty"
            );
            check_present(
                cards.get(donor).map(Vec::as_slice).unwrap_or_default(),
                donor,
            );
        } else {
            // Several Workshop IDs can show the same printed starter.
            check_present(rows, &identity);
        }
    }
}

#[test]
fn sixty_original_free_agents() {
    let cards = load_ledger();
    for serial in 61..=120 {
        let identity = format!("FA-{serial:03}");
        let rows = cards.get(&identity).map(Vec::as_slice).unwrap_or_default();
        assert_eq!(rows.len(), 1, "{identity} must have exactly one source");
        check_present(rows, &identity);
        assert_eq!(rows[0].instances, "1", "{identity} source instance count");
    }
}

#[test]
fn workshop_ids_identify_distinct_sources() {
    let cards = load_ledger();
    let mut seen = HashMap::new();
    for row in cards
        .values()
        .flatten()
        .filter(|row| !row.tts_id.is_empty())
    {
        if let Some(previous) = seen.insert(&row.tts_id, &row.identity) {
            panic!(
                "Workshop ID {} reused for {} and {}",
                row.tts_id, previous, row.identity
            );
        }
    }
}
