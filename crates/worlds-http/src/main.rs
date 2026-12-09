//! `worlds` — local Probrel Worlds server (M0).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use worlds_http::{AppState, Config, router};

#[derive(Parser)]
#[command(
    name = "worlds",
    version,
    about = "Probrel Worlds Studio — local server (M0 walking skeleton)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the API and Studio on localhost.
    Serve {
        /// Workspace directory; runs are stored in `<workspace>/runs`.
        #[arg(long)]
        workspace: PathBuf,
        /// Directory with World Packs (one subdirectory per pack).
        #[arg(long, default_value = "packs")]
        packs: PathBuf,
        /// Built Studio directory.
        #[arg(long, default_value = "apps/studio/dist")]
        studio: PathBuf,
        /// Address to bind; only loopback unless --allow-non-loopback.
        #[arg(long, default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
        host: IpAddr,
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Permit binding a non-loopback address (no authentication exists in M0).
        #[arg(long)]
        allow_non_loopback: bool,
    },
}

fn main() -> ExitCode {
    let Command::Serve {
        workspace,
        packs,
        studio,
        host,
        port,
        allow_non_loopback,
    } = Cli::parse().command;
    if !host.is_loopback() && !allow_non_loopback {
        eprintln!("worlds: refusing to bind {host}: M0 has no authentication; use 127.0.0.1");
        return ExitCode::from(64);
    }
    let config = Config {
        workspace,
        packs_dir: packs,
        studio_dir: Some(studio.clone()),
    };
    let state = match AppState::start(&config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("worlds: cannot start: {e}");
            return ExitCode::FAILURE;
        }
    };
    for (dir, e) in state.pack_errors() {
        eprintln!("worlds: pack `{dir}` is unavailable: {e}");
    }
    eprintln!("worlds: packs available: {:?}", state.pack_ids());
    if !studio.join("index.html").is_file() {
        eprintln!(
            "worlds: Studio not found at {}; build it with `npm --prefix apps/studio run build`",
            studio.display()
        );
    }
    let app = router(state, Some(&studio));
    let addr = SocketAddr::new(host, port);
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("worlds: {e}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("worlds: cannot bind {addr}: {e}");
                return ExitCode::FAILURE;
            }
        };
        eprintln!("worlds: serving http://{addr}/");
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        match axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("worlds: {e}");
                ExitCode::FAILURE
            }
        }
    })
}
