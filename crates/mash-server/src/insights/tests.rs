use super::*;

#[test]
fn insights_deadline_is_bounded() {
    let with = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(RUNTIME_TIMEOUT_HEADER, value.parse().unwrap());
        timeout(&headers).ok()
    };
    assert_eq!(timeout(&HeaderMap::new()).ok(), Some(DEFAULT_TIMEOUT_MS));
    assert_eq!(with("150000"), Some(150_000));
    for invalid in ["0", "150001", "-1", "soon", ""] {
        assert_eq!(with(invalid), None, "{invalid}");
    }
}
