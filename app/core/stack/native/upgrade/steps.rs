//! The `PostgreSQL` work an upgrade is made of: reading what the database
//! holds, the backup, `pg_upgrade` and the exchange of the two directories.
use super::super::cluster::{STOP, TOOL, Tools, psql_arguments};
use super::super::database::{BUILD_FILE, KEPT_FILE};
use super::super::layout::Layout;
use super::record::{Contents, Upgrade, kept_note, staging};
use crate::AppError;
use crate::platform::daemon::{self, Signal};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The bound on a backup, `pg_upgrade` and the statistics after it.
pub(super) const LONG: Duration = Duration::from_mins(120);
/// Room the upgraded database's own files take with `--link`: its catalogs,
/// write-ahead log and `pg_upgrade`'s schema dump, with a margin.
pub(super) const LINK_ROOM: u64 = 512 * 1024 * 1024;

/// What the database on `port` holds, and its size in bytes.
pub(super) async fn measure(
    tools: &Tools<'_>,
    port: u16,
    password: &str,
) -> Result<(Contents, u64), AppError> {
    let ask = |sql: &str| {
        let command = format!("--command={sql}");
        let extra = [
            "--tuples-only",
            "--no-align",
            "--field-separator=|",
            &command,
        ];
        psql_arguments(port, "mash", &extra)
    };
    let environment = [("PGPASSWORD", password)];
    let present = tools
        .output(
            "psql",
            &ask("SELECT to_regclass('mash.messages') IS NOT NULL, to_regclass('public._sqlx_migrations') IS NOT NULL, pg_database_size('mash')"),
            &environment,
            TOOL,
        )
        .await?;
    let unreadable = || tools.failed("its contents could not be read");
    let fields: Vec<&str> = present.trim().split('|').collect();
    let [history, migrations, bytes] = fields[..] else {
        return Err(unreadable());
    };
    let bytes: u64 = bytes.parse().map_err(|_| unreadable())?;
    let schema = if migrations == "t" {
        "(SELECT coalesce(max(version), 0) FROM public._sqlx_migrations WHERE success)"
    } else {
        "0"
    };
    let counted = if history == "t" {
        "(SELECT count(*) FROM mash.chats), (SELECT count(*) FROM mash.messages), (SELECT count(*) FROM mash.records)"
    } else {
        "0, 0, 0"
    };
    let row = tools
        .output(
            "psql",
            &ask(&format!("SELECT {schema}, {counted}")),
            &environment,
            LONG,
        )
        .await?;
    let numbers = row
        .trim()
        .split('|')
        .map(str::parse)
        .collect::<Result<Vec<i64>, _>>()
        .map_err(|_| unreadable())?;
    let [schema, chats, messages, records] = numbers[..] else {
        return Err(unreadable());
    };
    Ok((
        Contents {
            schema,
            chats,
            messages,
            records,
        },
        bytes,
    ))
}

/// Refuse, with the numbers, when `available` bytes cannot hold a backup of
/// `backup` bytes beside the upgraded database's own files.
pub(super) fn room(available: u64, backup: u64, place: &Path) -> Result<(), AppError> {
    let needed = backup.saturating_add(LINK_ROOM);
    if available >= needed {
        return Ok(());
    }
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    Err(AppError::configuration(format!(
        "Upgrading the history database needs about {} MB free in {}: up to {} MB for the backup made first and {} MB for the upgraded database's own files, which share the rest with the earlier one. {} MB are free. Nothing was changed; free some space and run `mash services start` again.",
        mb(needed),
        place.display(),
        mb(backup),
        mb(LINK_ROOM),
        mb(available)
    )))
}

/// Write the whole `mash` database on `port` to `path` in `pg_dump`'s
/// custom format, which `pg_restore` of this and later majors reads.
pub(super) async fn back_up(
    tools: &Tools<'_>,
    port: u16,
    password: &str,
    path: &Path,
) -> Result<(), AppError> {
    let mut file: OsString = "--file=".into();
    file.push(path);
    let arguments: Vec<OsString> = [
        "--host=127.0.0.1".to_owned(),
        format!("--port={port}"),
        "--username=mash".to_owned(),
        "--dbname=mash".to_owned(),
        "--format=custom".to_owned(),
        "--no-password".to_owned(),
    ]
    .map(OsString::from)
    .into_iter()
    .chain([file])
    .collect();
    tools
        .run("pg_dump", &arguments, &[("PGPASSWORD", password)], LONG)
        .await?;
    crate::platform::sync_file(path).map_err(AppError::io)
}

/// Whether the backup at `path` opens, and lists the history's tables when
/// the database had them.
pub(super) async fn opens(
    tools: &Tools<'_>,
    path: &Path,
    contents: &Contents,
) -> Result<bool, AppError> {
    let arguments = [OsString::from("--list"), path.into()];
    let Ok(listed) = tools.output("pg_restore", &arguments, &[], TOOL).await else {
        return Ok(false);
    };
    Ok(contents.schema == 0
        || ["TABLE DATA mash chats", "TABLE DATA mash messages"]
            .iter()
            .all(|table| listed.contains(table)))
}

/// `initdb` arguments that make the new database match the earlier one's
/// page checksums, which `pg_upgrade` requires.
pub(super) async fn checksums(
    tools: &Tools<'_>,
    data: &Path,
) -> Result<Vec<&'static str>, AppError> {
    let arguments = [OsString::from("-D"), data.into()];
    let control = tools
        .output("pg_controldata", &arguments, &[], TOOL)
        .await?;
    let version = control
        .lines()
        .find_map(|line| line.strip_prefix("Data page checksum version:"))
        .map(str::trim)
        .ok_or_else(|| tools.failed("`pg_controldata` named no checksum version"))?;
    Ok(if version == "0" {
        vec!["--no-data-checksums"]
    } else {
        vec!["--data-checksums"]
    })
}

/// `pg_upgrade` from the `earlier` build's data directory to the staging
/// one, linking files; `--check` only checks, changing nothing.
pub(super) fn pg_upgrade_arguments(
    layout: &Layout,
    earlier: &Path,
    later: &Path,
    port: u16,
    check: bool,
) -> Vec<OsString> {
    let pair = |name: &str, path: &Path| {
        let mut option = OsString::from(name);
        option.push(path);
        option
    };
    let mut arguments = vec![
        pair("--old-bindir=", &earlier.join("bin")),
        pair("--new-bindir=", &later.join("bin")),
        pair("--old-datadir=", &layout.postgres()),
        pair("--new-datadir=", &staging(layout)),
        pair("--socketdir=", &super::record::work(layout)),
        format!("--old-port={port}").into(),
        format!("--new-port={port}").into(),
        "--username=mash".into(),
        "--link".into(),
    ];
    if check {
        arguments.push("--check".into());
    }
    arguments
}

/// Stop a `PostgreSQL` that a stopped start or `pg_upgrade` left running on
/// `data`. It counts only while the process it records is alive and its
/// port or socket is there.
pub(super) async fn stop_leftover(data: &Path) -> Result<(), AppError> {
    let Ok(text) = std::fs::read_to_string(data.join("postmaster.pid")) else {
        return Ok(());
    };
    let lines: Vec<&str> = text.lines().collect();
    let Some(pid) = lines
        .first()
        .and_then(|line| line.trim().parse::<u32>().ok())
    else {
        return Ok(());
    };
    let port = lines
        .get(3)
        .and_then(|line| line.trim().parse::<u16>().ok());
    let socket = lines
        .get(4)
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .zip(port)
        .map(|(directory, port)| Path::new(directory).join(format!(".s.PGSQL.{port}")));
    let answers = port.is_some_and(|port| {
        std::net::TcpStream::connect_timeout(
            &(std::net::Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_millis(500),
        )
        .is_ok()
    });
    if !daemon::alive(pid) || !(answers || socket.is_some_and(|socket| socket.exists())) {
        return Ok(());
    }
    let _ = daemon::signal(pid, Signal::Interrupt);
    let asked = std::time::Instant::now();
    while daemon::alive(pid) {
        if asked.elapsed() > STOP {
            return Err(AppError::conflict(format!(
                "PostgreSQL (process {pid}) still runs on {} and did not stop when asked. Stop it, then run `mash services start` again. Nothing was changed.",
                data.display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// Put the earlier database back as it was before `pg_upgrade --link`:
/// its control file under its own name again, the upgraded copy removed.
/// Only for an upgrade whose new database was never started outside
/// `pg_upgrade`.
pub(super) fn put_back(layout: &Layout) -> Result<(), AppError> {
    let global = layout.postgres().join("global");
    let (control, renamed) = (global.join("pg_control"), global.join("pg_control.old"));
    if !control.exists() && renamed.exists() {
        std::fs::rename(&renamed, &control).map_err(AppError::io)?;
        crate::platform::sync_directory(&global).map_err(AppError::io)?;
    }
    for directory in [staging(layout), super::record::work(layout)] {
        match std::fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(AppError::io(error));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Move the earlier data directory aside, marked as kept, and the upgraded
/// one into its place. Each part is skipped when done, so an interrupted
/// exchange is finished by running it again.
pub(super) fn switch(layout: &Layout, upgrade: &Upgrade) -> Result<(), AppError> {
    let (current, kept, upgraded) = (layout.postgres(), upgrade.kept(layout), staging(layout));
    if !kept.exists() {
        crate::platform::write_private(
            &current.join(KEPT_FILE),
            &kept_note(upgrade, &current),
            0o600,
        )
        .map_err(AppError::io)?;
        std::fs::rename(&current, &kept).map_err(AppError::io)?;
    }
    if upgraded.exists() && !current.exists() {
        crate::platform::write_private(
            &upgraded.join(BUILD_FILE),
            &format!("{}\n", upgrade.to),
            0o600,
        )
        .map_err(AppError::io)?;
        std::fs::rename(&upgraded, &current).map_err(AppError::io)?;
    }
    if !current.exists() {
        return Err(AppError::shared(format!(
            "The upgraded history database is neither in {} nor beside it. Nothing was deleted; restore the backup in {}.",
            current.display(),
            upgrade.directory(layout).display()
        )));
    }
    crate::platform::sync_directory(&layout.data()).map_err(AppError::io)
}

/// The unpacked build of `build`, or another build of its major version,
/// with what `pg_upgrade` runs from the earlier side.
pub(super) fn earlier_program(programs: &Path, build: &str) -> Option<PathBuf> {
    let usable = |directory: &Path| {
        ["bin/postgres", "bin/pg_ctl", "bin/pg_controldata"]
            .iter()
            .all(|tool| directory.join(tool).is_file())
    };
    let exact = programs.join(format!("postgresql-{build}"));
    if usable(&exact) {
        return Some(exact);
    }
    let major = build.split('.').next()?;
    let prefix = format!("postgresql-{major}.");
    let mut found: Vec<PathBuf> = std::fs::read_dir(programs)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| entry.path())
        .filter(|path| usable(path))
        .collect();
    found.sort();
    found.pop()
}
