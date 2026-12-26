use super::market::py_isoformat;

#[test]
fn stored_times_read_as_python_writes_them() {
    let at: jiff::Timestamp = "2025-01-01T09:30:00Z".parse().expect("time");
    assert_eq!(py_isoformat(at), "2025-01-01T09:30:00");
    let at: jiff::Timestamp = "2025-01-01T09:30:00.000120Z".parse().expect("time");
    assert_eq!(py_isoformat(at), "2025-01-01T09:30:00.000120");
}

#[test]
fn an_nps_scheme_is_read_from_its_name() {
    use super::portfolio::nps_scheme;
    assert_eq!(nps_scheme("SBI PENSION FUND SCHEME E - TIER I"), Some('E'));
    assert_eq!(
        nps_scheme("NPS TRUST- A/C HDFC PENSION FUND SCHEME C - TIER II"),
        Some('C')
    );
    assert_eq!(nps_scheme("  lic pension fund scheme g tier 1 "), Some('G'));
    assert_eq!(nps_scheme("SCHEME E without a tier"), None);
    assert_eq!(nps_scheme("SCHEMES E - TIER I"), None);
    // Python's \s and \b, which the regex crate reads differently.
    assert_eq!(nps_scheme("SBI SCHEME E TIER\x1fI"), Some('E'));
    assert_eq!(nps_scheme("SBI SCHEME E\u{301} TIER I"), Some('E'));
    assert_eq!(nps_scheme("SBI SCHEME E TIER I\u{301}"), Some('E'));
    assert_eq!(nps_scheme("SBI SCHEME EX TIER I"), None);
    assert_eq!(nps_scheme("SBI SCHEME E\nTIER I"), None);
    assert_eq!(nps_scheme("SCHEME E - TIER III"), None);
    assert_eq!(nps_scheme("SCHEME 1 TIER I SCHEME G - TIER 2"), Some('G'));
}

#[test]
fn types_are_reported_and_listed_as_the_investor_knows_them() {
    use super::portfolio::reported_type;
    use dhan_domain::AssetType;
    assert_eq!(reported_type(AssetType::Sgb), AssetType::Gold);
    assert_eq!(reported_type(AssetType::Rd), AssetType::Rd);
}
