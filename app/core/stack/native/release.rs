//! The programs a service without containers runs, pinned: one archive for
//! each platform, with the size and SHA-256 its publisher's release states.
use super::super::selection::Platform;

/// A program Mash downloads for the service. The Mash server is not one: it
/// is the `mash-server` beside this `mash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core::stack) enum Program {
    Postgres,
    Qdrant,
    /// Astral's `uv`, which `mash insights install` builds the Insights
    /// runtime's environment with. Mash runs its own copy only.
    Uv,
}

/// One downloadable archive and what it must hash to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Asset {
    pub(super) name: &'static str,
    pub(super) size: u64,
    pub(super) sha256: &'static str,
}

/// `PostgreSQL`'s major version: data one major wrote, another cannot read.
pub(super) const POSTGRES_MAJOR: &str = "19";
/// The build that initialises a new data directory.
pub(super) const POSTGRES_VERSION: &str = "19.0.0";
/// The Qdrant the Compose file pins too.
pub(super) const QDRANT_VERSION: &str = "1.20.0";
/// The newest `uv` release when it was pinned, 2026-12-09.
pub(super) const UV_VERSION: &str = "0.13.13";

impl Program {
    /// What the service itself runs; `uv` is downloaded only to install
    /// the Insights runtime.
    pub(super) const SERVICE: [Self; 2] = [Self::Postgres, Self::Qdrant];

    pub(super) const fn version(self) -> &'static str {
        match self {
            Self::Postgres => POSTGRES_VERSION,
            Self::Qdrant => QDRANT_VERSION,
            Self::Uv => UV_VERSION,
        }
    }

    /// What a person calls it.
    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL 19.0",
            Self::Qdrant => "Qdrant 1.20.0",
            Self::Uv => "uv 0.13.13",
        }
    }

    /// Its directory under `programs`.
    pub(super) fn directory(self) -> String {
        let name = match self {
            Self::Postgres => "postgresql",
            Self::Qdrant => "qdrant",
            Self::Uv => "uv",
        };
        format!("{name}-{}", self.version())
    }

    /// The files an unpacked copy must have to be used.
    pub(super) const fn executables(self) -> &'static [&'static str] {
        match self {
            // The last three upgrade a database an earlier major wrote.
            Self::Postgres => &[
                "bin/postgres",
                "bin/initdb",
                "bin/psql",
                "bin/pg_isready",
                "bin/pg_dump",
                "bin/pg_restore",
                "bin/pg_upgrade",
            ],
            Self::Qdrant => &["qdrant"],
            Self::Uv => &["uv"],
        }
    }

    /// The release's download directory, without a trailing slash.
    pub(super) fn base(self) -> String {
        match self {
            Self::Postgres => format!(
                "https://github.com/theseus-rs/postgresql-binaries/releases/download/{POSTGRES_VERSION}"
            ),
            Self::Qdrant => {
                format!("https://github.com/qdrant/qdrant/releases/download/v{QDRANT_VERSION}")
            }
            Self::Uv => {
                format!("https://github.com/astral-sh/uv/releases/download/{UV_VERSION}")
            }
        }
    }

    /// The archive for `platform`, where one is pinned.
    ///
    /// `PostgreSQL`: release `19.0.0` of
    /// <https://github.com/theseus-rs/postgresql-binaries>. Each digest is the
    /// one in the release's own `NAME.sha256` file and the one GitHub's
    /// release API reports for the asset, read on 2026-12-10
    /// (`gh api repos/theseus-rs/postgresql-binaries/releases/tags/19.0.0`).
    /// Linux uses the release's musl builds, which carry their own C
    /// library and run on any Linux. Its glibc builds need glibc 2.36 or
    /// newer, which Ubuntu 22.04 and RHEL 9 do not have: the choice trades
    /// about 65 MB of download for running everywhere.
    ///
    /// Qdrant: release `v1.20.0` of <https://github.com/qdrant/qdrant>, sizes
    /// and digests from GitHub's release API on 2026-12-09
    /// (`gh api repos/qdrant/qdrant/releases/tags/v1.20.0`). Linux uses the
    /// statically linked musl builds: the `x86_64` glibc build needs glibc
    /// 2.39, and aarch64 has only a musl build.
    ///
    /// `uv`: release `0.13.13` of <https://github.com/astral-sh/uv>, sizes
    /// and digests from GitHub's release API on the same day
    /// (`gh api repos/astral-sh/uv/releases/tags/0.13.13`); the release's
    /// own `NAME.sha256` files state the same digests. Linux uses the
    /// statically linked musl builds, which run on any Linux.
    pub(super) const fn asset(self, platform: Platform) -> Option<Asset> {
        let (name, size, sha256) = match (self, platform) {
            (Self::Postgres, Platform::LinuxX86_64) => (
                "postgresql-19.0.0-x86_64-unknown-linux-musl.tar.gz",
                104_513_505,
                "5bbea18a2a2d68ac33918a996d0d7f5dc7a1088d4dbddb21260e12126ab11076",
            ),
            (Self::Postgres, Platform::LinuxAarch64) => (
                "postgresql-19.0.0-aarch64-unknown-linux-musl.tar.gz",
                102_619_414,
                "baefb622ca278e5568dac317e10ef8b2d5321eefa5c09c8cf01398766d709d32",
            ),
            (Self::Postgres, Platform::MacosAarch64) => (
                "postgresql-19.0.0-aarch64-apple-darwin.tar.gz",
                89_923_330,
                "3165a453906bb345f54e189f65db828a76d60e7696191afd26fca6dc73ba51a4",
            ),
            (Self::Qdrant, Platform::LinuxX86_64) => (
                "qdrant-x86_64-unknown-linux-musl.tar.gz",
                33_773_335,
                "b03a64616a1f41ddab78b480a318466541765f19835318113b1821cbea8df52c",
            ),
            (Self::Qdrant, Platform::LinuxAarch64) => (
                "qdrant-aarch64-unknown-linux-musl.tar.gz",
                31_475_234,
                "bd8a458b8ef8006ce2c603c5bd6d1d973e39d787f794008dd959112e747c3bb7",
            ),
            (Self::Qdrant, Platform::MacosAarch64) => (
                "qdrant-aarch64-apple-darwin.tar.gz",
                29_070_255,
                "531904e822050790bb8c1da6705f801ee48b91eb4c229d0d605ff06f6331b20a",
            ),
            (Self::Uv, Platform::LinuxX86_64) => (
                "uv-x86_64-unknown-linux-musl.tar.gz",
                19_066_733,
                "926d1122d4033fc7ff0d710d65430d98fdb2fad1fd527ee7fb78ad244910a271",
            ),
            (Self::Uv, Platform::LinuxAarch64) => (
                "uv-aarch64-unknown-linux-musl.tar.gz",
                17_433_667,
                "f6eab0649a3544e687ef5ecacac27130054fbbb53251f9bc97302bd10cd95fbe",
            ),
            (Self::Uv, Platform::MacosAarch64) => (
                "uv-aarch64-apple-darwin.tar.gz",
                14_775_736,
                "9e859ab62a9ad9a37ad8f33bb6982fd1529f1d6cd166355b77eb30fec703a5e5",
            ),
            (_, Platform::MacosX86_64 | Platform::Windows | Platform::Other) => return None,
        };
        Some(Asset { name, size, sha256 })
    }
}
