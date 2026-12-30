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
    chat::OutboundChat,
    command::{Posture, PostureCommand},
    stamp::{Stamp, Stamped},
    zoning::LeaveCommand,
};
use std::{
    env,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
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

/// A request to sit, stand or duck, made in the admission it names.
fn posture(session_id: u64, spawn_id: u16, posture: Posture) -> ClientCommand {
    ClientCommand::Posture(Stamped {
        stamp: Stamp::now(session_id),
        command: PostureCommand::Set { spawn_id, posture },
    })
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
    let session = AtomicU64::new(0);
    let own = AtomicU32::new(0);
    let seen = AtomicU32::new(0);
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
                player,
                ..
            }) => {
                println!("entered; {} capabilities", capabilities.len());
                if env::var("EQ_LIVE_SIT").is_ok() {
                    session.store(*session_id, Ordering::Relaxed);
                    own.store(u32::from(player.spawn_id), Ordering::Relaxed);
                    choose.send(posture(*session_id, player.spawn_id, Posture::Sitting))?;
                }
                // One line to the guild channel, only when asked: a guildless
                // character hears nothing, so it is only the send that shows.
                if env::var("EQ_LIVE_SAY").is_ok() {
                    choose.send(ClientCommand::SendChat(OutboundChat::Say("hello".into())))?;
                }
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
            ClientEvent::World(WorldEvent::Posture { spawn_id, posture }) => {
                println!("posture of {spawn_id}: {posture:?}");
            }
            // Only the kind of line is printed, never its words or names.
            ClientEvent::Record(record) => {
                println!("record {}", record_kind(&record.event));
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
        // Sitting is undone a while later, so the character is left standing.
        if session.load(Ordering::Relaxed) != 0 && seen.fetch_add(1, Ordering::Relaxed) == 40 {
            let spawn = u16::try_from(own.load(Ordering::Relaxed)).unwrap();
            choose.send(posture(
                session.load(Ordering::Relaxed),
                spawn,
                Posture::Standing,
            ))?;
            println!("stood up");
        }
        Ok(())
    });
    println!("outcome {outcome:?}");
    // A camp ends with the server closing the zone connection once the
    // logout reaches it; anything else must end cleanly.
    let camped_out = logging_out.load(Ordering::Relaxed);
    assert!(outcome.is_ok() || camped_out, "{outcome:?}");
}

/// What kind of line a record is, without its text.
fn record_kind(event: &eq_network::client::RecordEvent) -> String {
    match event {
        eq_network::client::RecordEvent::Chat(chat) => {
            format!(
                "chat {:?} from opcode {:#06x}",
                chat.channel_name, chat.opcode
            )
        }
        eq_network::client::RecordEvent::DecodeError(_) => "decode error".to_owned(),
        _ => "other".to_owned(),
    }
}
