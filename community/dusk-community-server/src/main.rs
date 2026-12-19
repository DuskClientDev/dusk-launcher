//! Dusk Community server command line: `serve`, `migrate`, role grants, audit verification and
//! evidence export. Settings come from `DUSK_COMMUNITY_*` environment variables.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use dusk_community::model::Role;
use dusk_community::store::Store;
use dusk_community_server::{router, AppState, Config, RateLimiter};

fn parse_role(value: &str) -> Result<Role, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "user" | "member" => Ok(Role::User),
        "moderator" | "mod" => Ok(Role::Moderator),
        "administrator" | "admin" => Ok(Role::Administrator),
        other => Err(format!(
            "Unknown role `{other}`. Use user, moderator or administrator. (Trust levels are promoted automatically from account age and activity; trust never skips moderation.)"
        )),
    }
}

fn usage() -> String {
    "\
dusk-community-server — Dusk Community's service

USAGE:
    dusk-community-server [serve]
    dusk-community-server migrate
    dusk-community-server role set <username> <user|moderator|administrator>
    dusk-community-server admin grant <username>
    dusk-community-server mod grant <username>
    dusk-community-server audit verify
    dusk-community-server evidence list
    dusk-community-server evidence export <evidence-id> <output-file>

ENVIRONMENT:
    DUSK_COMMUNITY_BIND              listen address (default 127.0.0.1:8787; put TLS in front)
    DUSK_COMMUNITY_DATA              data directory (default ./community-data)
    DUSK_COMMUNITY_REGISTRATIONS     on/off (default on)
    DUSK_COMMUNITY_RATE_LIMITS       on/off (default on)
    DUSK_COMMUNITY_BOOTSTRAP_ADMIN   username that becomes the first administrator on sign-up
    DUSK_COMMUNITY_BLOCKED_HASHES    comma-separated SHA-256 digests of known-bad images

Run `serve` without `DUSK_COMMUNITY_BOOTSTRAP_ADMIN` set, then grant the first administrator
from this command line with `admin grant <username>`."
        .to_string()
}

fn open(config: &Config) -> Result<Store, String> {
    Store::open(&config.data_dir, config.blocked_hashes.clone()).map_err(|e| format!("{e}"))
}

async fn serve(config: Config) -> Result<(), String> {
    let store = Store::open(&config.data_dir, config.blocked_hashes.clone())
        .map_err(|e| format!("could not open the data directory: {e}"))?;
    let admins = store.admin_count().unwrap_or(0);
    let wake = Arc::new(tokio::sync::Notify::new());
    let w = wake.clone();
    store.set_wake(Arc::new(move || w.notify_waiters()));
    let store = Arc::new(store);
    let state = AppState::new(
        store.clone(),
        config.registrations,
        config.bootstrap_admin.clone(),
        RateLimiter::new(config.rate_limits),
    );
    let app = router(state);

    let listener = tokio::net::TcpListener::bind(&config.bind)
        .await
        .map_err(|e| format!("could not listen on {}: {e}", config.bind))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    println!("Dusk Community listening on http://{address}");
    println!("  data directory: {}", config.data_dir.display());
    println!(
        "  registrations: {}",
        if config.registrations { "open" } else { "closed" }
    );
    println!(
        "  rate limits: {}",
        if config.rate_limits { "on" } else { "off (not recommended)" }
    );
    println!(
        "  automated checks: text and link rules active; uploads are inspected and held for human review before publication; automated image classification is not available"
    );
    if admins == 0 {
        match config.bootstrap_admin.as_deref() {
            Some(name) => println!(
                "  administrators: none yet — @{name} will become administrator on registration"
            ),
            None => println!(
                "  administrators: none yet — register an account, then run `dusk-community-server admin grant <username>`"
            ),
        }
    }
    if !address.ip().is_loopback() {
        eprintln!(
            "warning: listening on a non-loopback address without TLS in the server; put a TLS reverse proxy in front of this port."
        );
    }

    // Periodic maintenance: trust-level promotion and pruning of expired sessions, old events,
    // old notifications and abandoned uploads. Audit rows are never pruned.
    let maintenance_store = store.clone();
    let maintenance = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(600));
        tick.tick().await;
        loop {
            tick.tick().await;
            let s = maintenance_store.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(n) = s.promote_trust() {
                    if n > 0 {
                        println!("[maintenance] promoted {n} account(s)");
                    }
                }
                if let Err(e) = s.prune() {
                    eprintln!("[maintenance] prune failed: {e}");
                }
            })
            .await;
        }
    });

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            println!("\nshutting down…");
        })
        .await
        .map_err(|e| format!("server error: {e}"))?;
    maintenance.abort();
    Ok(())
}

async fn run(args: Vec<String>, config: Config) -> Result<(), String> {
    let first = args.first().map(String::as_str).unwrap_or("serve");
    match first {
        "serve" => serve(config).await,
        "migrate" => {
            let store = open(&config)?;
            let health = store.health(config.registrations);
            println!(
                "Data directory {} is at schema version {} ({} bytes).",
                config.data_dir.display(),
                health.version,
                store.db_bytes()
            );
            let verified = store.verify_audit_chain().map_err(|e| e.to_string())?;
            println!("{}", verified.message);
            Ok(())
        }
        "role" => {
            if args.len() != 4 || args[1] != "set" {
                return Err(usage());
            }
            let role = parse_role(&args[3])?;
            let store = open(&config)?;
            store.grant_role(&args[2], role).map_err(|e| e.to_string())?;
            println!("@{} is now {}.", args[2], role.label().to_lowercase());
            Ok(())
        }
        "admin" | "mod" => {
            if args.len() != 3 || args[1] != "grant" {
                return Err(usage());
            }
            let role = if first == "admin" {
                Role::Administrator
            } else {
                Role::Moderator
            };
            let store = open(&config)?;
            store.grant_role(&args[2], role).map_err(|e| e.to_string())?;
            println!("@{} is now {}.", args[2], role.label().to_lowercase());
            Ok(())
        }
        "audit" => {
            if args.len() != 2 || args[1] != "verify" {
                return Err(usage());
            }
            let store = open(&config)?;
            let verification = store.verify_audit_chain().map_err(|e| e.to_string())?;
            println!("{}", verification.message);
            if verification.ok {
                Ok(())
            } else {
                Err("The audit chain did not verify. Preserve the database and investigate before serving.".into())
            }
        }
        "evidence" => match args.get(1).map(String::as_str) {
            Some("list") => {
                let store = open(&config)?;
                let entries = store.evidence_list_local().map_err(|e| e.to_string())?;
                if entries.is_empty() {
                    println!("No held safety evidence.");
                }
                for e in entries {
                    println!(
                        "{}  {}:{}  created {}  legal_hold={}  sha256={}  {}",
                        e.id, e.target_kind, e.target_id, e.created_at, e.legal_hold, e.sha256, e.hold_reason
                    );
                }
                Ok(())
            }
            Some("export") => {
                if args.len() != 4 {
                    return Err(usage());
                }
                let store = open(&config)?;
                let path = PathBuf::from(&args[3]);
                let entry = store
                    .export_evidence_local(&args[2], &path)
                    .map_err(|e| e.to_string())?;
                println!(
                    "Exported evidence {} ({}:{}) to {} (owner-only permissions; the export is recorded in the audit log).",
                    entry.id,
                    entry.target_kind,
                    entry.target_id,
                    path.display()
                );
                Ok(())
            }
            _ => Err(usage()),
        },
        "-h" | "--help" | "help" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("Unknown command `{other}`.\n\n{}", usage())),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = Config::from_env();
    match run(args, config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if message.starts_with("USAGE:\n") || message.contains("\n\nUSAGE:") {
                eprintln!("{message}");
            } else {
                eprintln!("error: {message}");
            }
            ExitCode::FAILURE
        }
    }
}
