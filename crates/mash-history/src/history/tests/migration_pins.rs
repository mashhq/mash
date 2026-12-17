//! A released migration never changes: a database records each applied
//! migration's `SQLx` checksum (SHA-384 of its file) and refuses to start when
//! the file it is given differs. `released-migrations.sha384` pins every
//! migration; adding one means appending its `sha384sum` line, and editing a
//! pinned one fails here, in `tools/check_migration_pins.py` (pre-push and
//! CI) and nowhere later than that. See "Migrations" in
//! docs/internal/development.md.
use super::super::MIGRATIONS;

const PINS: &str = include_str!("../../../released-migrations.sha384");

fn pins() -> Vec<(i64, &'static str, &'static str)> {
    PINS.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (checksum, file) = line.split_once("  ").expect("a sha384sum line");
            let version = file.split_once('_').expect("VERSION_NAME.sql").0;
            (version.parse().expect("a numeric version"), file, checksum)
        })
        .collect()
}

#[test]
fn every_migration_matches_its_released_checksum() {
    let pins = pins();
    for migration in MIGRATIONS.iter() {
        let Some((_, file, checksum)) = pins.iter().find(|pin| pin.0 == migration.version) else {
            panic!(
                "migration {} ({}) has no pin: append `sha384sum {}_*.sql` from crates/mash-history/migrations to crates/mash-history/released-migrations.sha384",
                migration.version, migration.description, migration.version
            );
        };
        assert_eq!(
            hex::encode(&migration.checksum),
            *checksum,
            "released migration {file} changed; a database that applied it refuses this build. Restore its text and put the change in a new migration"
        );
    }
    let versions: Vec<i64> = MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .collect();
    for (version, file, _) in &pins {
        assert!(
            versions.contains(version),
            "pinned migration {file} is missing; released migrations are never removed"
        );
    }
}
