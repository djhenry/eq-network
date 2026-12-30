//! Enters a zone on a stock `EQEmu` server that serves the `RoF2` client.
//!
//! Run by hand against a server you run or may use, with the settings in the
//! environment; it prints only the kinds of event, never names or addresses:
//!
//! ```console
//! EQ_LIVE_HOST=... EQ_LIVE_PORT=5999 EQ_LIVE_ACCOUNT=... EQ_LIVE_PASSWORD=... \
//!   EQ_LIVE_CHARACTER=... cargo +1.99.0 test -p eq-network --features rof2 \
//!   --test live_rof2 -- --ignored --nocapture
//! ```
#![cfg(feature = "rof2")]

use eq_network::client::{
    CancellationToken, Client, ClientCommand, ClientConfig, ClientEvent, ClientIdentity,
    RunOptions, ServerProtocol,
};
use eq_network::world::{CampStatus, WorldEvent};
use eq_network_game::{
    stamp::{Stamp, Stamped},
    zoning::LeaveCommand,
};
use std::{
    env,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

fn setting(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// The event's own kind, and the kind of the world event it carries.
fn kind(event: &ClientEvent) -> String {
    let value = serde_json::to_value(event).unwrap();
    let outer = value["type"].as_str().unwrap_or("?").to_owned();
    match value["data"]["type"].as_str() {
        Some(inner) => format!("{outer}/{inner}"),
        None => outer,
    }
}

#[test]
#[ignore = "requires a RoF2 EQEmu server and an account on it"]
fn a_rof2_session_enters_a_zone() {
    let mut config = ClientConfig::for_protocol(
        ServerProtocol::EqEmuRof2,
        setting("EQ_LIVE_ACCOUNT"),
        setting("EQ_LIVE_PASSWORD"),
        "",
        setting("EQ_LIVE_CHARACTER"),
    );
    config.host = setting("EQ_LIVE_HOST");
    config.port = setting("EQ_LIVE_PORT").parse().unwrap();
    let client = Client::new(config, ClientIdentity::new("live-test", "live-test")).unwrap();
    let cancel = CancellationToken::default();
    let (choose, commands) = mpsc::channel::<ClientCommand>();
    let mut options = RunOptions::default();
    options.reconnect = false;
    options.reconnect_attempts = 0;
    let seconds = env::var("EQ_LIVE_SECONDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(15);
    options.zone_duration = Some(Duration::from_secs(seconds));
    let logging_out = AtomicBool::new(false);
    let outcome = client.run_with_commands(&cancel, options, &commands, |event| {
        match &event {
            ClientEvent::World(WorldEvent::ServerSelection { selection_id, .. }) => {
                choose.send(ClientCommand::SelectServer {
                    selection_id: *selection_id,
                    index: 0,
                })?;
            }
            ClientEvent::World(WorldEvent::Entered {
                session_id,
                capabilities,
                ..
            }) => {
                println!("entered; {} capabilities", capabilities.len());
                // Camping is the one command the test sends, and only when asked.
                if env::var("EQ_LIVE_CAMP").is_ok() {
                    choose.send(ClientCommand::Leave(Stamped {
                        stamp: Stamp::now(*session_id),
                        command: LeaveCommand::Camp,
                    }))?;
                }
            }
            ClientEvent::World(WorldEvent::Camp(status)) => {
                println!("camp {status:?}");
                if matches!(status, CampStatus::LoggingOut) {
                    logging_out.store(true, Ordering::Relaxed);
                }
            }
            ClientEvent::Progress(stage) => println!("stage {stage:?}"),
            ClientEvent::Gap(gap) => println!(
                "gap {:?} opcode {:#06x} {:?} x{} len {}..{} {:?}",
                gap.stage,
                gap.opcode,
                gap.name,
                gap.count,
                gap.min_length,
                gap.max_length,
                gap.kind
            ),
            ClientEvent::Diagnostic(text) => println!("diagnostic {text}"),
            other => println!("event {}", kind(other)),
        }
        Ok(())
    });
    println!("outcome {outcome:?}");
    // A camp ends with the server closing the zone connection once the
    // logout reaches it; anything else must end cleanly.
    let camped_out = logging_out.load(Ordering::Relaxed);
    assert!(outcome.is_ok() || camped_out, "{outcome:?}");
}
