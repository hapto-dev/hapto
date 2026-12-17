//! MIDI's Capability Inquiry (MIDI-CI v1.2), with every message read and
//! written.
//!
//! [`Message::read`] reads a MIDI-CI message from a SysEx's bytes, and
//! [`Message::write`] writes one back. A [`Message`] carries the header's
//! fields and a [`Body`], which has a variant for each message that MIDI-CI
//! defines, from Discovery to Property Exchange and Process Inquiry.
//!
//! The types beside it carry what MIDI-CI addresses and announces:
//!
//! - [`Muid`], the id that names a device's MIDI-CI on a port.
//! - [`Address`], the channel, group or function block that a message is for.
//! - [`Identity`] and [`Categories`], what Discovery announces.
//! - [`ProfileId`] and [`ProfileIds`], the five bytes that name a profile, and
//!   a list of them, with the levels in [`level`].
//! - [`Acknowledgement`], with the status codes in [`ack`] and [`nak`].
//! - [`PropertyCapabilities`] and [`PropertyChunk`], Property Exchange's
//!   fields, and the [`property`] module, which cuts a message into chunks
//!   and holds the status codes and the Mcoded7 encoding of its common rules.
//! - [`ReportKinds`], the values in [`report`], and [`ReportRequest`], for
//!   Process Inquiry's MIDI Message Report.
//!
//! The [`profiles`] module has a module for each published profile, with its
//! ID and the formats of its details replies and its Profile Specific Data.
//!
//! A message keeps the version it came with, and its fields are that
//! version's, as [`Body`] says. Reading is lenient, so that a responder can
//! reply to what it can read, and [`Message::check_rules`] checks a message
//! against the rules of MIDI-CI that its bytes don't enforce, such as which
//! address each message allows. Reading borrows the SysEx's bytes and
//! allocates nothing, and no input makes the crate panic. It builds without
//! `std` and depends on nothing, so a device's firmware can use it as a plugin
//! does.
//!
// The items that this paragraph links to exist only with the feature.
#![cfg_attr(
    feature = "alloc",
    doc = "With the `alloc` feature, which is on by default, the crate also takes
part in MIDI-CI:

- [`Responder`] replies to management, Profile Configuration and Process
  Inquiry for a [`Device`], which lists the profiles that it offers as
  [`Offer`]s and sends the MIDI Message Reports that it accepts.
- [`Initiator`] finds devices with Discovery and sends them inquiries and
  requests.
- [`conformance::run`] checks a MIDI-CI device's management, Profile
  Configuration and Process Inquiry against MIDI-CI's rules through a
  [`conformance::Port`].
"
)]
// The items that this paragraph links to exist only with the feature.
#![cfg_attr(
    feature = "pe",
    doc = "With the `pe` feature, the crate also takes part in Property Exchange,
with JSON and zlib and without `std`. The responder serves the resources
that a [`PropertyExchange`] configuration, the device's offers, its
[`Programs`] and its [`Controllers`] give, the initiator gets, sets and
subscribes to a device's
resources and hands out each reply as a [`PropertyEvent`], and the
conformance suite checks a device's Property Exchange.
"
)]
//!
//! # Examples
//!
//! An initiator sends a Discovery to every device, and a piano replies to
//! it:
//!
//! ```
//! use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
//!
//! let daw = Muid::from_random(0x5EED_0001);
//! let piano = Muid::from_random(0x5EED_0002);
//! let research = |model| Identity { manufacturer: [0x7D, 0, 0], family: 1, model, revision: [0, 1, 0, 0] };
//!
//! let announced = Discovery { identity: research(1), categories: Categories::PROFILES, max_sysex: 8192, output_path: 0 };
//! let discovery = Message::new(0, Address::FunctionBlock, daw, Muid::BROADCAST, Body::Discovery(announced));
//! let mut sent = Vec::new();
//! discovery.write(&mut sent)?;
//!
//! // The piano reads it and replies to its sender.
//! let heard = Message::read(0, &sent)?;
//! let Body::Discovery(theirs) = heard.body else { return Err("not a Discovery".into()) };
//! let ours = Discovery {
//!     identity: research(2),
//!     categories: Categories::PROFILES | Categories::PROCESS_INQUIRY,
//!     max_sysex: 8192,
//!     output_path: theirs.output_path,
//! };
//! let reply = Message::new(0, Address::FunctionBlock, piano, heard.source, Body::DiscoveryReply { device: ours, function_block: None });
//! let mut back = Vec::new();
//! reply.write(&mut back)?;
//! assert_eq!(Message::read(0, &back)?.destination, daw);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![no_std]
// Nothing in the crate may panic on what it reads, so it refuses indexing,
// unwrap, expect, panic and unchecked arithmetic outside its unit tests.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]
// Shows the feature a gated item needs on docs.rs, which builds with all of
// them and `--cfg docsrs` (`[package.metadata.docs.rs]`).
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "alloc")]
extern crate alloc;

mod acknowledgement;
mod address;
#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
pub mod conformance;
mod identity;
#[cfg(feature = "alloc")]
mod initiator;
mod message;
mod muid;
mod process;
mod profile;
pub mod profiles;
pub mod property;
mod read;
#[cfg(feature = "alloc")]
mod responder;
mod rules;
mod write;

pub use acknowledgement::{Acknowledgement, ack, nak};
pub use address::Address;
pub use identity::{Categories, Identity};
#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
pub use initiator::{Discovered, Initiator};
#[cfg(feature = "pe")]
#[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
pub use initiator::{
    PropertyError, PropertyEvent, PropertyFailure, PropertyReply, PropertyRequest,
};
pub use message::{Body, Discovery, Header, Message, ReadError, VERSION, WriteError};
pub use muid::Muid;
pub use process::{ReportKinds, ReportRequest, report};
pub use profile::{ProfileId, ProfileIds, ProfileIter, level};
pub use property::{PropertyCapabilities, PropertyChunk};
#[cfg(feature = "pe")]
#[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
pub use responder::{
    BankPc, ControllerBuilder, ControllerEntry, ControllerMessage, Controllers, ProgramBuilder,
    ProgramEntry, Programs, PropertyExchange, TypeHint, Usage, step_value,
};
#[cfg(feature = "alloc")]
#[cfg_attr(docsrs, doc(cfg(feature = "alloc")))]
pub use responder::{Config, ConfigError, Device, Offer, ProfileChange, Responder};
pub use rules::RuleError;
