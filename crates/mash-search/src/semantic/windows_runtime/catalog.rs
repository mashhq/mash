//! Use the Windows ML catalog to install `TensorRT RTX` explicitly. Resolve its
//! Microsoft Store package through Windows when starting inference offline.
use crate::AppError;
use ort::{environment::Environment, memory::DeviceType};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const HELPER: &str = "mash-winml-catalog.exe";
const HELPER_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mash-winml-catalog.exe"));
const ARCHIVE: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.ai.machinelearning/2.6.93/microsoft.windows.ai.machinelearning.2.6.93.nupkg";
const SHA256: &str = "219bd7862a617f63f95e598c1c7e3b7c21c1e0fa28bf54ff9e6484d72ff6eba6";
const MAX_ARCHIVE: u64 = 64 * 1024 * 1024;
const MAX_LIBRARY: u64 = 32 * 1024 * 1024;
const LIBRARIES: [&str; 3] = [
    "Microsoft.Windows.AI.MachineLearning.dll",
    "onnxruntime.dll",
    "DirectML.dll",
];
const PROVIDER: &str = "TensorRT-RTX";

fn nvidia_gpu(environment: &Environment) -> bool {
    environment.devices().any(|device| {
        let hardware = device.hardware_device();
        hardware.ty() == DeviceType::GPU
            && hardware
                .vendor()
                .is_ok_and(|vendor| vendor.to_ascii_lowercase().contains("nvidia"))
    })
}

pub(in crate::semantic) fn install() -> Result<(), AppError> {
    if !nvidia_gpu(&super::environment()?) || installed_path()?.is_some() {
        return Ok(());
    }
    let staging = tempfile::tempdir().map_err(AppError::io)?;
    extract(staging.path())?;
    provider_path(staging.path(), "install", Duration::from_secs(180))?
        .map(|_| ())
        .ok_or_else(|| AppError::model("Windows ML did not install a provider library"))
}

fn extract(directory: &Path) -> Result<(), AppError> {
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .and_then(|client| client.get(ARCHIVE).send())
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| AppError::model(format!("could not download Windows ML: {error}")))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_ARCHIVE + 1)
        .read_to_end(&mut bytes)
        .map_err(AppError::io)?;
    if bytes.len() as u64 > MAX_ARCHIVE || hex::encode(Sha256::digest(&bytes)) != SHA256 {
        return Err(AppError::model(
            "Windows ML download did not match its checksum",
        ));
    }
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| invalid_archive(&error))?;
    for library in LIBRARIES {
        let entry = archive
            .by_name(&format!("runtimes/win-x64/native/{library}"))
            .map_err(|error| invalid_archive(&error))?;
        if !entry.is_file() || entry.size() > MAX_LIBRARY {
            return Err(AppError::model("invalid Windows ML runtime library"));
        }
        let mut output = std::fs::File::create(directory.join(library)).map_err(AppError::io)?;
        if std::io::copy(&mut entry.take(MAX_LIBRARY + 1), &mut output).map_err(AppError::io)?
            > MAX_LIBRARY
        {
            return Err(AppError::model(
                "Windows ML runtime library exceeds its size limit",
            ));
        }
    }
    Ok(())
}

fn invalid_archive(error: &zip::result::ZipError) -> AppError {
    AppError::model(format!("invalid Windows ML runtime archive: {error}"))
}

fn provider_path(
    directory: &Path,
    mode: &str,
    timeout: Duration,
) -> Result<Option<PathBuf>, AppError> {
    let helper = directory.join(HELPER);
    std::fs::write(&helper, HELPER_BYTES).map_err(AppError::io)?;
    let path =
        mash_model::platform::process::exchange_blocking(&helper, &[mode.into()], timeout, 32_768)
            .map_err(|error| {
                AppError::model(format!("Windows ML catalog: {}", error.error.message))
            })?;
    if path.is_empty() {
        return Ok(None);
    }
    let path = String::from_utf8(path)
        .map(PathBuf::from)
        .map_err(|_| AppError::model("Windows ML catalog returned an invalid provider path"))?;
    if !path.is_absolute() || !path.is_file() {
        return Err(AppError::model(
            "Windows ML catalog returned no installed provider library",
        ));
    }
    Ok(Some(path))
}

fn installed_path() -> Result<Option<PathBuf>, AppError> {
    let staging = tempfile::tempdir().map_err(AppError::io)?;
    provider_path(staging.path(), "ready", Duration::from_secs(3))
}

pub(in crate::semantic) fn ready() -> Result<Option<Environment>, AppError> {
    static REGISTERED: Mutex<Option<bool>> = Mutex::new(None);
    let environment = super::environment()?;
    if !nvidia_gpu(&environment) {
        return Ok(None);
    }
    let mut registered = REGISTERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if registered.is_none() {
        let Some(path) = installed_path()? else {
            return Ok(None);
        };
        environment
            .register_ep_library(PROVIDER, path)
            .map_err(|error| {
                AppError::model(format!("could not register TensorRT RTX: {error}"))
            })?;
        *registered = Some(
            environment
                .devices()
                .any(|device| device.ep().ok() == Some(PROVIDER)),
        );
    }
    if *registered == Some(false) {
        return Err(AppError::model(
            "Windows ML did not expose a TensorRT RTX device",
        ));
    }
    Ok(Some(environment))
}
