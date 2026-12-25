//! Tests that each published profile's details replies and Profile Specific
//! Data read and write in the layouts that the profile's specification gives,
//! a file for each profile:
//! - `channels`: the reply to details target 0x00, which every profile shares.
//! - `piano`: the Piano Profile's details and velocity curves.
//! - `orchestral`: the Orchestral Articulation Profile's two details replies.
//! - `drum_map`: the Default Drum Note Map Profile's tables and its details
//!   reply, in each of the three lengths that its specification gives.
//! - `mpe`: the MPE Profile's details reply, its channel response, and the
//!   negotiation of channels in its Appendix A.
//! - `drawbar_organ`: the Drawbar Organ Profile's levels and details reply.
//! - `cc_map`: the Default Control Change Mapping Profile's reset values, and
//!   the controllers that it defines.
//! - `ids`: the IDs of the Default Control Change Mapping, Rotary Speaker and
//!   both General MIDI 2 profiles, which define no details and no data, that
//!   the nine profiles' IDs differ, and General MIDI 2 at the function block.
//!
//! Between them, the files check that each ID is its specification's, that
//! the specifications' messages and tables read and write back to the same
//! bytes, that reading keeps reserved bits and values and refuses what a
//! format can't hold, and that writing refuses what the wire can't carry.

#[path = "../common/mod.rs"]
mod common;

mod cc_map;
mod channels;
mod drawbar_organ;
mod drum_map;
mod ids;
mod mpe;
mod orchestral;
mod piano;

use hapto_ci::{Address, Body, Message};

/// Returns the SysEx of a message from the device to the initiator, as the
/// specifications' tables frame it: `7E`, the channel, `0D`, the Sub-ID#2,
/// version 2, both MUIDs, and `body`.
fn sysex(sub_id: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x7E, 0x00, 0x0D, sub_id, 0x02];
    out.extend(common::piano().to_bytes());
    out.extend(common::daw().to_bytes());
    out.extend(body);
    out
}

/// Returns the bytes of `body` sent from the device to the initiator on
/// channel 1.
fn written(body: Body<'_>) -> Vec<u8> {
    let message = Message::new(0, Address::Channel(0), common::piano(), common::daw(), body);
    let mut out = Vec::new();
    message.write(&mut out).expect("the message writes");
    out
}

/// Returns the body of the message that `sysex` holds.
fn read(sysex: &[u8]) -> Body<'_> {
    let message = Message::read(0, sysex).expect("the message reads");
    assert_eq!(
        (message.source, message.destination),
        (common::piano(), common::daw())
    );
    message.body
}
