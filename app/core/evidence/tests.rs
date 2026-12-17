#[test]
fn fixed_queries_pass_the_service_validator() {
    for (sql, parameters) in super::statements::all() {
        let names: Vec<_> = parameters.keys().cloned().collect();
        crate::analytics::sql::check(&sql, &names)
            .unwrap_or_else(|error| panic!("{sql}: {}", error.error.message));
    }
}
