#[cfg(windows)]
use clap::Parser;

#[cfg(windows)]
#[derive(Parser)]
#[command(about = "Serve Mash embeddings from a Windows ML GPU")]
struct Arguments {
    /// Loopback address. Use a private HTTPS proxy for remote access.
    #[arg(long)]
    listen: std::net::SocketAddr,
    /// Root of the model installation written by mash models install.
    #[arg(long)]
    models: std::path::PathBuf,
    /// Private file containing a 64-digit hexadecimal bearer token.
    #[arg(long)]
    token_file: std::path::PathBuf,
}

#[cfg(windows)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args = Arguments::parse();
    match mash_search::semantic::remote::worker::serve(args.listen, args.models, &args.token_file)
        .await
    {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.error.message);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("Mash's Windows ML embedding worker requires Windows");
    std::process::ExitCode::FAILURE
}
