//! What a `RoF2` session sends in the zone, one request at a time.
//!
//! Each request here has the opcode of `RoF2`'s own message
//! (`utils/patches/patch_RoF2.conf`) and the body stock `EQEmu` reads for it.
//! A request with no arm is refused by name, so nothing goes out for it.
//! The opcodes are the ones a `RoF2` session of another client was seen to
//! use against a `RoF2` `EQEmu` world; the bodies are inferred from the
//! server's source until a line below says it was watched.
use crate::{command::EncodedCommand, request::Request, request::Sender};
use anyhow::{ensure, Result};

/// `OP_Camp`: starts the server's camp timer. The server reads no body.
pub const CAMP_OPCODE: u16 = 0x28ec;
/// `OP_Logout`: sent once the camp timer completes. No body.
pub const LOGOUT_OPCODE: u16 = 0x4ac6;
/// `OP_SpawnAppearance`: `SpawnAppearance_Struct`, the spawn, the kind of
/// change and its value, the layout Titanium also uses.
pub const SPAWN_APPEARANCE_OPCODE: u16 = 0x0971;
/// The appearance kind that sets the posture (`AT_Anim`).
const POSTURE_KIND: u16 = 14;

/// The packet for one request, or a refusal naming the request.
///
/// # Errors
/// Refuses a request the `RoF2` generation has no arm for, and one whose
/// values the packet cannot carry, such as a posture before the zone gave
/// the player a spawn.
pub fn encode(request: &Request, sender: Sender<'_>) -> Result<EncodedCommand> {
    match request {
        Request::Camp => Ok(EncodedCommand {
            opcode: CAMP_OPCODE,
            body: Vec::new(),
        }),
        Request::Logout => Ok(EncodedCommand {
            opcode: LOGOUT_OPCODE,
            body: Vec::new(),
        }),
        Request::Posture(posture) => {
            let spawn = sender.spawn_id.unwrap_or(0);
            ensure!(spawn != 0, "posture requires an own-spawn ID");
            let mut body = spawn.to_le_bytes().to_vec();
            body.extend_from_slice(&POSTURE_KIND.to_le_bytes());
            body.extend_from_slice(&posture.appearance().to_le_bytes());
            Ok(EncodedCommand {
                opcode: SPAWN_APPEARANCE_OPCODE,
                body,
            })
        }
        // Each command family has its own `RoF2` arm in the encoder, and
        // refuses by name where it has none.
        Request::Command(command) => {
            crate::command::encode(crate::GameDialect::Rof2, command, sender.name)
        }
        other => anyhow::bail!("this client generation cannot send {other:?} yet"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Posture;

    const PLAYER: Sender<'static> = Sender {
        name: "Tester",
        spawn_id: Some(0x1234),
    };

    #[test]
    fn camp_and_logout_send_their_opcodes_with_no_body() {
        let camp = encode(&Request::Camp, PLAYER).unwrap();
        assert_eq!((camp.opcode, camp.body.len()), (0x28ec, 0));
        let logout = encode(&Request::Logout, PLAYER).unwrap();
        assert_eq!((logout.opcode, logout.body.len()), (0x4ac6, 0));
    }

    #[test]
    fn a_posture_names_the_spawn_the_kind_and_the_value() {
        for (posture, value) in [
            (Posture::Standing, Posture::Standing.appearance()),
            (Posture::Sitting, Posture::Sitting.appearance()),
            (Posture::Ducking, Posture::Ducking.appearance()),
        ] {
            let sent = encode(&Request::Posture(posture), PLAYER).unwrap();
            assert_eq!(sent.opcode, 0x0971);
            assert_eq!(sent.body.len(), 8);
            assert_eq!(&sent.body[..2], &0x1234u16.to_le_bytes());
            assert_eq!(&sent.body[2..4], &14u16.to_le_bytes());
            assert_eq!(&sent.body[4..], &value.to_le_bytes());
        }
        // The three postures must differ, or the packet says nothing.
        let values: std::collections::BTreeSet<u32> =
            [Posture::Standing, Posture::Sitting, Posture::Ducking]
                .iter()
                .map(|posture| posture.appearance())
                .collect();
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn a_posture_without_a_spawn_is_refused_rather_than_sent_for_spawn_zero() {
        for spawn_id in [None, Some(0)] {
            let sender = Sender {
                name: "Tester",
                spawn_id,
            };
            assert!(encode(&Request::Posture(Posture::Sitting), sender).is_err());
        }
    }

    #[test]
    fn a_request_with_no_arm_is_refused_by_name() {
        let error = encode(&Request::TrackingList, PLAYER).unwrap_err();
        assert!(error.to_string().contains("TrackingList"), "{error}");
    }
}
