use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::bail;
use clap::{Parser, Subcommand};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use wkx_db::Database;
use wkx_server::{AppState, build_router, normalize_database_url};

#[derive(Debug, Parser)]
#[command(
    name = "wkx",
    version,
    about = "Self-hosted KNX engineering & commissioning server"
)]
struct Cli {
    /// Address and port to bind the HTTP server to
    #[arg(long, env = "WKX_BIND", default_value = "127.0.0.1:8080")]
    bind: SocketAddr,

    /// SQLite database path or connection URI
    #[arg(long, env = "WKX_DB", default_value = "./wkx.db")]
    db: String,

    /// Optional default KNXnet/IP gateway endpoint (e.g. 192.168.1.10:3671)
    #[arg(long, env = "WKX_KNX_GATEWAY")]
    knx_gateway: Option<SocketAddr>,

    /// Enable verbose KNX TX/RX frame logging (debug level for wkx_knx and wkx_server)
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Discover KNXnet/IP gateways on the local network
    Discover {
        /// Discovery wait timeout in milliseconds
        #[arg(long, default_value_t = 2000)]
        timeout_ms: u64,
    },
    /// Probe plain KNXnet/IP tunneling against a gateway endpoint
    Probe {
        /// Gateway IPv4 endpoint (e.g. 192.168.1.10:3671)
        endpoint: SocketAddr,
        /// Request timeout in milliseconds
        #[arg(long, default_value_t = 3000)]
        timeout_ms: u64,
    },
    /// Import a .knxprod, .vd1-.vd5, or .knxproj archive into the SQLite database
    Import {
        /// Path to a .knxprod, .vd1-.vd5, or .knxproj file
        path: PathBuf,
        /// Optional password for encrypted .knxproj or .vd* files
        #[arg(long)]
        password: Option<String>,
        /// Refresh master/catalog tables only without overwriting projects or devices
        #[arg(long, default_value_t = false)]
        catalog_only: bool,
    },
    /// Compile offline memory images for all applications inside a .knxprod or .vd1-.vd5
    Compile {
        /// Path to a .knxprod or .vd1-.vd5 file
        path: PathBuf,
    },
    /// Read a KNX device's MaskVersion (read-only A_DeviceDescriptor_Read)
    ReadDevice {
        /// Gateway IPv4 endpoint (e.g. 192.168.1.38:3671)
        gateway: SocketAddr,
        /// Target device Individual Address (e.g. 15.15.255 or 1.1.10)
        pa: wkx_knx::IndividualAddress,
        /// Request timeout in milliseconds
        #[arg(long, default_value_t = 3000)]
        timeout_ms: u64,
    },
    /// Monitor live KNX bus telegrams via a gateway
    Monitor {
        /// Gateway IPv4 endpoint (e.g. 192.168.1.38:3671)
        gateway: SocketAddr,
        /// Duration to monitor in seconds
        #[arg(long, default_value_t = 5)]
        duration_secs: u64,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    let default_filter = if cli.verbose {
        "info,wkx_knx=debug,wkx_server=debug"
    } else {
        "info"
    };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    match cli.command {
        Some(Command::Discover { timeout_ms }) => {
            let gateways = wkx_knx::discover_gateways(Duration::from_millis(timeout_ms)).await?;
            if gateways.is_empty() {
                println!("No KNXnet/IP gateways discovered within {timeout_ms} ms.");
            } else {
                for gw in gateways {
                    println!(
                        "{} | {} | PA={} | MAC={} | tunneling={} | secure={}",
                        gw.endpoint,
                        gw.friendly_name,
                        gw.individual_address,
                        gw.mac_address,
                        gw.supports_tunneling,
                        gw.supports_security
                    );
                }
            }
            Ok(())
        }
        Some(Command::Probe {
            endpoint,
            timeout_ms,
        }) => {
            let res =
                wkx_knx::test_tunneling_connection(endpoint, Duration::from_millis(timeout_ms))
                    .await?;
            println!(
                "Tunneling OK: endpoint={} channel_id={} assigned_pa={} connection_state_ok={} disconnected_cleanly={}",
                res.endpoint,
                res.channel_id,
                res.assigned_individual_address,
                res.connection_state_ok,
                res.disconnected_cleanly
            );
            Ok(())
        }
        Some(Command::Import {
            path,
            password,
            catalog_only,
        }) => {
            let db_url = normalize_database_url(&cli.db);
            let db = Database::connect(&db_url).await?;

            if path.is_dir() {
                let path_clone = path.clone();
                let projects = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                    Ok(wkx_catalog::parse_ets_project_store(&path_clone)?)
                })
                .await??;

                println!(
                    "Parsed {} project(s) from ETS6 store '{}'",
                    projects.len(),
                    path.display()
                );
                for project in &projects {
                    if catalog_only {
                        let summary = db.save_knxproj_catalog_only(project).await?;
                        print_catalog_import_summary(
                            &format!("Refreshed catalog from '{}'", project.name),
                            &summary,
                        );
                    } else {
                        let summary = db.save_knxproj(project).await?;
                        print_project_import_summary("Imported ETS6 project", &summary);
                    }
                }
                return Ok(());
            }

            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();

            match ext.as_str() {
                "knxprod" => {
                    let path_clone = path.clone();
                    let (tx, rx) = tokio::sync::mpsc::channel::<wkx_db::CatalogStreamItem>(4);

                    let parse_handle = tokio::task::spawn_blocking(
                        move || -> anyhow::Result<(Vec<String>, Vec<String>)> {
                            let file = std::fs::File::open(&path_clone)?;
                            let mut prods_out = Vec::new();
                            let mut apps_out = Vec::new();
                            wkx_catalog::parse_knxprod_streaming(
                                file,
                                |master| {
                                    tx.blocking_send(wkx_db::CatalogStreamItem::Master(master))
                                        .map_err(|_| {
                                            wkx_catalog::CatalogError::InvalidArchive(
                                                "catalog import stream closed".to_string(),
                                            )
                                        })
                                },
                                |_hw, prods| {
                                    for prod in &prods {
                                        prods_out.push(format!(
                                            "  Product: {} ({}) app={}",
                                            prod.order_number,
                                            prod.text,
                                            prod.application_program_id.as_deref().unwrap_or("-")
                                        ));
                                    }
                                    if prods.is_empty() {
                                        return Ok(());
                                    }
                                    tx.blocking_send(wkx_db::CatalogStreamItem::Products(prods))
                                        .map_err(|_| {
                                            wkx_catalog::CatalogError::InvalidArchive(
                                                "catalog import stream closed".to_string(),
                                            )
                                        })
                                },
                                |app| {
                                    apps_out.push(format!(
                                        "  Application: {} ({}) mask={} params={} com_objects={} has_dca_or_plugin={}",
                                        app.id,
                                        app.name,
                                        app.mask_version,
                                        app.parameters.len(),
                                        app.com_objects.len(),
                                        app.has_dca_or_plugin
                                    ));
                                    tx.blocking_send(wkx_db::CatalogStreamItem::Application(
                                        Box::new(app),
                                    ))
                                    .map_err(|_| {
                                        wkx_catalog::CatalogError::InvalidArchive(
                                            "catalog import stream closed".to_string(),
                                        )
                                    })
                                },
                            )?;
                            tx.blocking_send(wkx_db::CatalogStreamItem::Commit)
                                .map_err(|_| {
                                    anyhow::anyhow!("catalog import stream closed before commit")
                                })?;
                            Ok((prods_out, apps_out))
                        },
                    );

                    let (db_res, parse_res) =
                        tokio::join!(db.save_knxprod_stream(rx), parse_handle);
                    let parse_result = parse_res?;
                    let (summary, prod_lines, app_lines) = match (db_res, parse_result) {
                        (Ok(s), Ok((pl, al))) => (s, pl, al),
                        (Err(wkx_db::DbError::StreamAborted), Err(e)) => return Err(e),
                        (Err(e), _) => return Err(e.into()),
                        (Ok(_), Err(e)) => return Err(e),
                    };

                    print_catalog_import_summary("Imported .knxprod", &summary);
                    for line in prod_lines {
                        println!("{line}");
                    }
                    for line in app_lines {
                        println!("{line}");
                    }
                    for warning in &summary.dca_or_plugin_warnings {
                        println!("  WARNING (DCA/Plugin): {warning}");
                    }
                    Ok(())
                }
                "vd1" | "vd2" | "vd3" | "vd4" | "vd5" | "vd_" => {
                    let path_clone = path.clone();
                    let pw_clone = password.clone();
                    let archive = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                        let file = std::fs::File::open(&path_clone)?;
                        Ok(wkx_catalog::parse_catalog_archive(
                            file,
                            pw_clone.as_deref(),
                        )?)
                    })
                    .await??;

                    let summary = db.save_knxprod(&archive).await?;
                    print_catalog_import_summary("Imported .vd* catalog", &summary);
                    for prod in &archive.products {
                        println!(
                            "  Product: {} ({}) app={}",
                            prod.order_number,
                            prod.text,
                            prod.application_program_id.as_deref().unwrap_or("-")
                        );
                    }
                    for app in &archive.applications {
                        println!(
                            "  Application: {} ({}) mask={} params={} com_objects={} has_dca_or_plugin={}",
                            app.id,
                            app.name,
                            app.mask_version,
                            app.parameters.len(),
                            app.com_objects.len(),
                            app.has_dca_or_plugin
                        );
                    }
                    for warning in &summary.dca_or_plugin_warnings {
                        println!("  WARNING (DCA/Plugin): {warning}");
                    }
                    Ok(())
                }
                "knxproj" => {
                    let path_clone = path.clone();
                    let project = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                        let file = std::fs::File::open(&path_clone)?;
                        Ok(wkx_catalog::parse_knxproj(file, password.as_deref())?)
                    })
                    .await??;

                    if catalog_only {
                        let summary = db.save_knxproj_catalog_only(&project).await?;
                        print_catalog_import_summary("Refreshed catalog from .knxproj", &summary);
                    } else {
                        let summary = db.save_knxproj(&project).await?;
                        print_project_import_summary("Imported .knxproj", &summary);
                    }
                    Ok(())
                }
                _ => {
                    bail!(
                        "unsupported file extension '.{ext}' for '{}'; expected .knxprod, .vd1-.vd5, .knxproj, or an ETS6 project directory",
                        path.display()
                    );
                }
            }
        }
        Some(Command::Compile { path }) => {
            let path_clone = path.clone();
            let archive = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let file = std::fs::File::open(&path_clone)?;
                Ok(wkx_catalog::parse_catalog_archive(file, None)?)
            })
            .await??;

            let empty_overrides = std::collections::HashMap::new();
            let empty_gas = std::collections::HashMap::new();
            for app in &archive.applications {
                let schema = wkx_compiler::evaluate_dynamic(app, &empty_overrides)?;
                let image = wkx_compiler::compile_memory_image(app, &schema, &[], &empty_gas)?;
                println!(
                    "Compiled {} ({}) mask={} channels={} active_cos={} segments={} overall_sha256={}",
                    image.application_id,
                    app.name,
                    image.mask_version,
                    schema.channels.len(),
                    schema.active_com_objects.len(),
                    image.segments.len(),
                    image.overall_sha256
                );
            }
            Ok(())
        }
        Some(Command::ReadDevice {
            gateway,
            pa,
            timeout_ms,
        }) => {
            let wait = Duration::from_millis(timeout_ms);
            let client = wkx_knx::TunnelingClient::connect(gateway, wait).await?;
            let mut session = wkx_knx::ManagementSession::connect(&client, pa, wait).await?;
            let mask_res = session.read_device_descriptor().await;
            let _ = session.disconnect().await;
            let _ = client.disconnect().await;
            let mask = mask_res?;
            println!("Device {pa} mask_version={mask}");
            Ok(())
        }
        Some(Command::Monitor {
            gateway,
            duration_secs,
        }) => {
            let client = wkx_knx::TunnelingClient::connect(gateway, Duration::from_secs(3)).await?;
            let mut rx = wkx_knx::KnxBus::subscribe(&client);
            println!("Monitoring KNX bus via {gateway} for {duration_secs}s...");
            let deadline = tokio::time::Instant::now() + Duration::from_secs(duration_secs);
            loop {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(Ok(frame)) => {
                        let tg = wkx_knx::BusTelegram::from_cemi(&frame);
                        println!(
                            "[{}] {} -> {} | {} | payload={}",
                            tg.message_code, tg.source, tg.destination, tg.apci, tg.payload_hex
                        );
                    }
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(n))) => {
                        tracing::warn!(skipped = n, "bus monitor lagged");
                    }
                    Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                    Err(_) => break,
                }
            }
            let _ = client.disconnect().await;
            Ok(())
        }
        None => {
            let db_url = normalize_database_url(&cli.db);
            let db = Database::connect(&db_url).await?;
            let interrupted = db.fail_interrupted_jobs().await?;
            if interrupted > 0 {
                tracing::warn!(
                    count = interrupted,
                    "marked interrupted commissioning jobs as failed"
                );
            }

            let gateway = match cli.knx_gateway {
                Some(gw) => Some(gw),
                None => db
                    .get_setting("knx.gateway")
                    .await?
                    .and_then(|s| s.trim().parse::<SocketAddr>().ok()),
            };

            let state = AppState::new(db, gateway);
            if let Some(gw) = gateway {
                let state_for_monitor = state.clone();
                tokio::spawn(async move {
                    match wkx_server::api::start_bus_monitor_for_gateway(&state_for_monitor, gw)
                        .await
                    {
                        Ok(()) => tracing::info!(%gw, "auto-started KNX bus monitor"),
                        Err(err) => {
                            tracing::warn!(%gw, error = ?err, "failed to auto-start KNX bus monitor")
                        }
                    }
                });
            }

            let app = build_router(state);
            let listener = TcpListener::bind(cli.bind).await?;
            tracing::info!(bind = %cli.bind, "wkx server listening");
            axum::serve(listener, app).await?;
            Ok(())
        }
    }
}

fn print_catalog_import_summary(label: &str, summary: &wkx_db::KnxProdImportSummary) {
    println!(
        "{label}: products={} applications={} manufacturers={} mask_versions={} dpts={}",
        summary.products_imported,
        summary.applications_imported,
        summary.manufacturers_imported,
        summary.mask_versions_imported,
        summary.datapoint_types_imported
    );
}

fn print_project_import_summary(label: &str, summary: &wkx_db::KnxProjImportSummary) {
    println!(
        "{label}: id={} name='{}' areas={} lines={} devices={} group_addresses={} catalog_products={} catalog_apps={}",
        summary.project_id,
        summary.name,
        summary.areas_imported,
        summary.lines_imported,
        summary.devices_imported,
        summary.group_addresses_imported,
        summary.catalog_products_imported,
        summary.catalog_applications_imported
    );
}
