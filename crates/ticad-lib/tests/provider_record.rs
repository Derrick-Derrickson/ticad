//! The part record, the provider trait and the documented REST schema (T5.014).

use ticad_lib::provider::{
    Capabilities, Currency, Decimal, Lifecycle, PartProvider, PartRecord, ProviderError,
    SearchQuery, SearchResponse,
};

const SCHEMA_PAGE: &str = include_str!("../../../docs/user/reference/schemas/part-provider.md");

/// The JSON example fenced as ```` ```json <name> ```` in the schema page.
fn example(name: &str) -> serde_json::Value {
    let fence = format!("```json {name}\n");
    let (_, rest) = SCHEMA_PAGE.split_once(&fence).expect("example is in the page");
    let (body, _) = rest.split_once("```").expect("example is closed");
    serde_json::from_str(body).expect("example is JSON")
}

/// Parse a documented example as `T` and check that writing it gives the same JSON.
fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(name: &str) -> T {
    let documented = example(name);
    let parsed: T = serde_json::from_value(documented.clone()).expect("example parses");
    assert_eq!(serde_json::to_value(&parsed).unwrap(), documented, "{name}");
    parsed
}

// req: REQ_LIB_104
#[test]
fn req_lib_104_part_record_round_trips_documented_schema() {
    let capabilities: Capabilities = round_trip("capabilities");
    assert!(capabilities.parametric_search && capabilities.part_detail);

    let query: SearchQuery = round_trip("search-request");
    assert_eq!(query.parameters[0].unit.as_deref(), Some("kΩ"));

    let response: SearchResponse = round_trip("search-response");
    assert_eq!(response.parts.len(), 2);

    let part: PartRecord = round_trip("part");
    assert_eq!(part.lifecycle, Some(Lifecycle::Active));
    assert_eq!(part.parameters[0].value, "10");
    let offer = &part.offers[0];
    assert_eq!(offer.stock, Some(12000));
    assert_eq!(offer.lead_time_days, Some(14));
    let price = &offer.price_breaks[1].unit_price;
    assert_eq!(price.amount, "0.0042".parse::<Decimal>().unwrap());
    assert_eq!(price.currency.as_str(), "EUR");
    assert!(part.footprints[0].sha256.is_some());
    assert!(part.models[0].sha256.is_some());

    // Every lifecycle state the page lists is read and written by that name.
    let row = SCHEMA_PAGE
        .lines()
        .find(|line| line.starts_with("| `lifecycle` | string |"))
        .expect("the lifecycle row is in the page");
    for state in [
        "preview",
        "active",
        "not_recommended",
        "last_time_buy",
        "obsolete",
        "unknown",
    ] {
        assert!(row.contains(&format!("`{state}`")), "{state}");
        let value = serde_json::Value::from(state);
        let parsed: Lifecycle = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(parsed == Lifecycle::Unknown, state == "unknown", "{state}");
        assert_eq!(serde_json::to_value(parsed).unwrap(), value);
    }

    // What ticad adds to a record is kept when the record is written.
    let mut stamped = part.clone();
    stamped.stamp("in-house", 1_700_000_000);
    let written = serde_json::to_string(&stamped).unwrap();
    assert_eq!(serde_json::from_str::<PartRecord>(&written).unwrap(), stamped);
}

#[test]
fn part_record_tolerates_missing_optional_fields() {
    let bare = r#"{"manufacturer":"Example Maker","part_number":"EM-1"}"#;
    let part: PartRecord = serde_json::from_str(bare).unwrap();
    assert_eq!(part, PartRecord::new("Example Maker", "EM-1"));
    assert_eq!(serde_json::to_string(&part).unwrap(), bare);

    let nulls: PartRecord = serde_json::from_str(
        r#"{"manufacturer":"Example Maker","part_number":"EM-1","description":null,
            "parameters":null,"lifecycle":null,"offers":null,"footprints":null,"models":null,
            "added_by_a_later_version":true}"#,
    )
    .unwrap();
    assert_eq!(nulls, part);

    let sparse: PartRecord = serde_json::from_str(
        r#"{"manufacturer":"Example Maker","part_number":"EM-1","lifecycle":"retired",
            "offers":[{}],"footprints":[{"url":"f.kicad_mod"}]}"#,
    )
    .unwrap();
    assert_eq!(sparse.lifecycle, Some(Lifecycle::Unknown));
    assert!(sparse.offers[0].price_breaks.is_empty());
    assert_eq!(sparse.footprints[0].sha256, None);

    assert_eq!(
        serde_json::from_str::<Capabilities>("{}").unwrap(),
        Capabilities::default()
    );
    let empty: SearchResponse = serde_json::from_str("{}").unwrap();
    assert!(empty.parts.is_empty());
    assert_eq!(
        serde_json::from_str::<SearchResponse>(r#"{"parts":null,"total":null}"#).unwrap(),
        empty
    );
    assert_eq!(
        serde_json::from_str::<Capabilities>(
            r#"{"parametric_search":null,"part_detail":null,"lifecycle":null,"offers":null,
                "footprints":null,"models":null,"max_page_size":null}"#
        )
        .unwrap(),
        Capabilities::default()
    );

    for missing in [r#"{"part_number":"EM-1"}"#, r#"{"manufacturer":"Example Maker"}"#] {
        assert!(serde_json::from_str::<PartRecord>(missing).is_err(), "{missing}");
    }
}

#[test]
fn part_record_money_is_an_exact_decimal_with_a_currency() {
    let decimal = |s: &str| s.parse::<Decimal>();
    for (text, shown) in [
        ("0", "0"),
        ("12", "12"),
        ("4.50", "4.5"),
        ("0.000001", "0.000001"),
        ("1.000000000000000000000000", "1"),
        ("18446744073709551615", "18446744073709551615"),
    ] {
        assert_eq!(decimal(text).unwrap().to_string(), shown);
    }
    for bad in ["", "-1", "+1", ".5", "5.", "1e3", "1,5", "1.2.3", "18446744073709551616"] {
        assert!(decimal(bad).is_err(), "{bad}");
    }
    assert!(decimal("0.0000000000000000001").is_err());
    assert!(serde_json::from_str::<Decimal>("0.1").is_err(), "a JSON number is a float");
    for bad in ["eur", "EURO", "E1R", ""] {
        assert!(bad.parse::<Currency>().is_err(), "{bad}");
    }
}

struct Fixed(PartRecord);

impl PartProvider for Fixed {
    fn name(&self) -> &str {
        "fixture"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn search(&self, _query: &SearchQuery) -> Result<Vec<PartRecord>, ProviderError> {
        let mut part = self.0.clone();
        part.stamp(self.name(), 1_700_000_000);
        Ok(vec![part])
    }

    fn get(&self, _id: &str) -> Result<Option<PartRecord>, ProviderError> {
        Ok(None)
    }
}

fn assert_send_sync<T: Send + Sync + ?Sized>() {}

#[test]
fn provider_trait_object_is_send() {
    assert_send_sync::<dyn PartProvider>();
    let mut claimed = PartRecord::new("Example Maker", "EM-1");
    claimed.provider = Some("claimed by the server".into());
    let provider: Box<dyn PartProvider> = Box::new(Fixed(claimed));
    let found = std::thread::spawn(move || provider.search(&SearchQuery::default()))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(found[0].provider.as_deref(), Some("fixture"));
    assert_eq!(found[0].fetched_at, Some(1_700_000_000));
}
