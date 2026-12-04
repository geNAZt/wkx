use std::net::SocketAddrV4;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use tracing_subscriber::{EnvFilter, fmt};
use wkx_knx::{EmulatedDevice, MockKnxGateway};

#[derive(Debug, Parser)]
#[command(
    name = "wkx-emu",
    version,
    about = "Clean-room KNX Device Emulator & Mock KNXnet/IP Tunneling Gateway"
)]
struct Cli {
    /// UDP bind address for the mock KNXnet/IP Tunneling gateway
    #[arg(long, env = "WKX_EMU_BIND", default_value = "127.0.0.1:13671")]
    bind: SocketAddrV4,

    /// Friendly name reported in KNXnet/IP SEARCH_RESPONSE
    #[arg(long, env = "WKX_EMU_NAME", default_value = "wkx Mock KNX Gateway")]
    name: String,

    /// Path(s) to emulated device hex-dump (.hex) or binary (.bin) state files
    #[arg(
        long = "device",
        env = "WKX_EMU_DEVICE",
        value_delimiter = ',',
        required = true
    )]
    devices: Vec<PathBuf>,

    /// Do not flush memory/property mutations back to the state file(s)
    #[arg(long, default_value_t = false)]
    readonly: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("wkx_emu=info,wkx_knx=info"));
    fmt().with_env_filter(filter).with_target(false).init();

    let cli = Cli::parse();

    let mut loaded_devices = Vec::with_capacity(cli.devices.len());
    for path in &cli.devices {
        let dev = EmulatedDevice::from_file(path.clone(), cli.readonly)
            .with_context(|| format!("failed loading emulated device from {}", path.display()))?;
        tracing::info!(
            pa = %dev.state.individual_address,
            mask = %dev.state.mask_version,
            name = %dev.state.name,
            file = %path.display(),
            readonly = cli.readonly,
            "loaded emulated KNX device"
        );
        loaded_devices.push(dev);
    }

    let gateway = MockKnxGateway::bind(cli.bind, cli.name, loaded_devices)
        .await
        .with_context(|| format!("failed binding mock KNXnet/IP gateway on {}", cli.bind))?;
    let bound = gateway.local_addr();
    tracing::info!(bind = %bound, "wkx mock KNXnet/IP gateway listening");

    let handle = gateway.spawn();
    tokio::select! {
        res = handle => {
            res.context("mock gateway task panicked")??;
        }
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down wkx-emu");
        }
    }

    Ok(())
}
