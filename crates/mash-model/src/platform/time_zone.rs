//! IANA time zones: whether a name is one, and the one this machine is set
//! to. Names are checked against the time zone database built into Mash, so
//! the answer is the same on every platform.

/// Whether `name` is an IANA time zone name the built-in database knows,
/// spelt as the database spells it (`Asia/Ho_Chi_Minh`, `UTC`). Older names
/// the database keeps as links, such as `Asia/Saigon`, count too.
pub fn is_time_zone(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && jiff::tz::db()
            .available()
            .any(|known| known.as_str() == name)
}

/// The IANA name of the time zone this machine is set to (`TZ`, then the
/// system's own setting), or `None` when it cannot be told or is not a name
/// the built-in database knows.
pub fn machine_time_zone() -> Option<String> {
    let zone = jiff::tz::TimeZone::try_system().ok()?;
    let name = zone.iana_name()?;
    is_time_zone(name).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_as_the_database_spells_them() {
        for name in ["UTC", "Asia/Ho_Chi_Minh", "Asia/Saigon", "Europe/Berlin"] {
            assert!(is_time_zone(name), "{name}");
        }
        for name in [
            "",
            "asia/ho_chi_minh",
            "Mars/Olympus_Mons",
            "+07:00",
            "../etc/passwd",
        ] {
            assert!(!is_time_zone(name), "{name}");
        }
    }

    #[test]
    fn the_machines_zone_is_a_known_name_when_there_is_one() {
        if let Some(name) = machine_time_zone() {
            assert!(is_time_zone(&name));
        }
    }
}
