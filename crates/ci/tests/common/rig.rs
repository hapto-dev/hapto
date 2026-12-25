//! A device whose behaviour each test sets, and a responder that replies for
//! it.

use hapto_ci::{
    Address, Body, Categories, Config, Device, Discovery, Identity, Message, Muid, Offer,
    ProfileChange, ProfileId, ReportKinds, ReportRequest, Responder,
};

use super::{DEFAULT_CC, MPE, PIANO, daw};

/// A profile of a whole group, with the research ID, which no product ships.
pub(crate) const RESEARCH_GROUP: ProfileId = ProfileId([0x7D, 0x00, 0x00, 0x01, 0x00]);
/// The General MIDI 2 Function Block Profile.
pub(crate) const GM2: ProfileId = ProfileId::standard(0x00, 0x00, 0x01, 0x01);

/// What a [`TestDevice`] sends back for Profile Specific Data: the data, in
/// reverse.
pub(crate) fn data_reply(data: &[u8]) -> Vec<u8> {
    data.iter().rev().copied().collect()
}

/// A device whose offers and replies a test sets.
#[derive(Debug, Default)]
pub(crate) struct TestDevice {
    pub(crate) offers: Vec<Offer>,
    /// Whether it refuses every change, as a device whose profiles are fixed
    /// does.
    pub(crate) fixed: bool,
    /// Whether a profile that turns off lists no channels, as a synth that
    /// counts its voices does.
    pub(crate) no_channels_when_off: bool,
    /// Pairs of profiles that can't be on together at one place.
    pub(crate) exclusive: Vec<(ProfileId, ProfileId)>,
    /// What `details` returns for target 0x40.
    pub(crate) details: Option<Vec<u8>>,
    /// What `details` returns for target 0x01, by the offer's group and
    /// address.
    pub(crate) drums: Vec<(u8, Address, Vec<u8>)>,
    /// How many times the responder read the details.
    pub(crate) detail_reads: std::cell::Cell<usize>,
    /// Every change that the responder passed on.
    pub(crate) changes: Vec<ProfileChange>,
    /// Every Profile Specific Data that reached it, with its sender.
    pub(crate) data: Vec<(ProfileId, Vec<u8>, Muid)>,
    /// Every MIDI Message Report that the responder passed on.
    pub(crate) reports: Vec<ReportRequest>,
    /// Whether it can't send a report, as a device whose queue is full.
    pub(crate) busy: bool,
    /// The programs that it lists: each one's title, bank, program and
    /// categories.
    #[cfg(feature = "pe")]
    pub(crate) programs: Vec<(String, u16, u8, Vec<&'static str>)>,
    /// The tags of the program at each place, for as many places as have
    /// any.
    #[cfg(feature = "pe")]
    pub(crate) tags: Vec<Vec<&'static str>>,
    /// The place of the program that it plays now.
    #[cfg(feature = "pe")]
    pub(crate) current: Option<usize>,
    /// How many times the responder read the programs.
    #[cfg(feature = "pe")]
    pub(crate) reads: std::cell::Cell<usize>,
    /// The controllers that it lists.
    #[cfg(feature = "pe")]
    pub(crate) controllers: hapto_ci::Controllers,
    /// Whether it writes each of its controllers into the responder's list
    /// through `Controllers::push` and the builder, as a plugin does, instead
    /// of copying its own list over the responder's.
    #[cfg(feature = "pe")]
    pub(crate) pushes_controllers: bool,
    /// How many times the responder read the controllers.
    #[cfg(feature = "pe")]
    pub(crate) controller_reads: std::cell::Cell<usize>,
}

impl TestDevice {
    /// Returns a piano with the Piano Profile on at channel 1, the Default
    /// Control Change Mapping Profile off there, MPE off at channel 2 for up
    /// to 16 channels, a group profile off and General MIDI 2 off at the
    /// function block.
    pub(crate) fn piano() -> TestDevice {
        TestDevice {
            offers: vec![
                Offer::channel(PIANO, 0, 0, true),
                Offer::channel(DEFAULT_CC, 0, 0, false),
                Offer {
                    max_channels: 16,
                    ..Offer::channel(MPE, 0, 1, false)
                },
                Offer::group(RESEARCH_GROUP, 0, false),
                Offer::function_block(GM2, false),
            ],
            ..TestDevice::default()
        }
    }

    /// Returns [`TestDevice::piano`] with three programs, the first of which
    /// it plays now: "Grand" and "Upright" in bank 0, and "Felt" in bank 1,
    /// which has no category. "Upright" alone has a tag.
    #[cfg(feature = "pe")]
    pub(crate) fn with_programs() -> TestDevice {
        TestDevice {
            programs: vec![
                ("Grand".into(), 0, 0, vec!["Piano"]),
                ("Upright".into(), 0, 1, vec!["Piano", "Keys"]),
                ("Felt".into(), 1, 0, Vec::new()),
            ],
            tags: vec![Vec::new(), vec!["Bright"]],
            current: Some(0),
            ..TestDevice::piano()
        }
    }

    /// Returns [`TestDevice::piano`] with four controllers: a filter mode
    /// with three labels and no priority first, a sustain pedal of priority
    /// 1, a volume of 14 bits of priority 2 in a group, and channel pressure
    /// that the piano sends too.
    #[cfg(feature = "pe")]
    pub(crate) fn with_controllers() -> TestDevice {
        use hapto_ci::{ControllerMessage, TypeHint, Usage, step_value};

        let mut device = TestDevice::piano();
        let controllers = &mut device.controllers;
        let mut mode = controllers.push("Filter mode", ControllerMessage::ControlChange(80));
        mode.steps(3).hint(TypeHint::ValueSelect);
        for (step, title) in (0..).zip(["Low pass", "Band pass", "High pass"]) {
            mode.label(step_value(step, 3).expect("a step"), title);
        }
        controllers
            .push("Sustain", ControllerMessage::ControlChange(64))
            .priority(1)
            .default_value(0)
            .hint(TypeHint::Momentary);
        controllers
            .push(
                "Volume",
                ControllerMessage::ControlChange14 { msb: 7, lsb: 39 },
            )
            .priority(2)
            .default_value(3_221_225_472)
            .param_path("/Mix/Volume");
        controllers
            .push("Pressure", ControllerMessage::ChannelPressure)
            .transmit(Usage::Absolute)
            .min_max(0, 2_147_483_648);
        device
    }

    /// Returns whether the device has `profile` on at `address`.
    pub(crate) fn is_on(&self, profile: ProfileId, address: Address) -> bool {
        self.offers
            .iter()
            .any(|offer| offer.profile == profile && offer.address == address && offer.on)
    }
}

impl Device for TestDevice {
    fn offers(&self, offers: &mut Vec<Offer>) {
        offers.extend_from_slice(&self.offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.changes.push(*change);
        if self.fixed {
            return;
        }
        let named = change.offer;
        let rival = self.exclusive.iter().find_map(|&(a, b)| {
            if a == named.profile {
                Some(b)
            } else if b == named.profile {
                Some(a)
            } else {
                None
            }
        });
        for offer in &mut self.offers {
            let here = offer.group == named.group && offer.address == named.address;
            if here && offer.profile == named.profile {
                offer.on = change.on;
                if !change.on && self.no_channels_when_off {
                    offer.channels = 0;
                }
                if change.on && change.channels > 0 && matches!(offer.address, Address::Channel(_))
                {
                    offer.channels = change.channels.min(offer.max_channels);
                }
            } else if here && change.on && Some(offer.profile) == rival {
                offer.on = false;
            }
        }
    }

    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        self.detail_reads.set(self.detail_reads.get() + 1);
        let details = match target {
            0x01 => self
                .drums
                .iter()
                .find(|(group, address, _)| (*group, *address) == (offer.group, offer.address))
                .map(|(.., details)| details),
            0x40 => self.details.as_ref(),
            _ => None,
        };
        reply.extend(details.into_iter().flatten());
        details.is_some()
    }

    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        self.data.push((offer.profile, data.to_vec(), from));
        reply.extend(data_reply(data));
    }

    fn report(&mut self, request: &ReportRequest) -> bool {
        self.reports.push(*request);
        !self.busy
    }

    #[cfg(feature = "pe")]
    fn programs(&self, programs: &mut hapto_ci::Programs) {
        self.reads.set(self.reads.get() + 1);
        for (place, (title, bank, program, categories)) in self.programs.iter().enumerate() {
            let bank_pc = hapto_ci::BankPc::new(*bank, *program).expect("7 and 14 bits");
            let mut entry = programs.push(title, bank_pc);
            for category in categories {
                entry.category(category);
            }
            for tag in self.tags.get(place).into_iter().flatten() {
                entry.tag(tag);
            }
        }
        if let Some(place) = self.current {
            programs.set_current(place);
        }
    }

    #[cfg(feature = "pe")]
    fn controllers(&self, controllers: &mut hapto_ci::Controllers) {
        self.controller_reads.set(self.controller_reads.get() + 1);
        if !self.pushes_controllers {
            controllers.copy_from(&self.controllers);
            return;
        }
        // It says only what differs from a new entry, as a plugin does.
        for controller in &self.controllers {
            let mut entry = controllers.push(controller.title(), controller.message());
            if controller.transmit() != hapto_ci::Usage::None {
                entry.transmit(controller.transmit());
            }
            if controller.recognize() != hapto_ci::Usage::Absolute {
                entry.recognize(controller.recognize());
            }
            if let Some(priority) = controller.priority() {
                entry.priority(priority);
            }
            if let Some(value) = controller.default_value() {
                entry.default_value(value);
            }
            if let Some(steps) = controller.steps() {
                entry.steps(steps);
            }
            if let Some((min, max)) = controller.min_max() {
                entry.min_max(min, max);
            }
            if !controller.param_path().is_empty() {
                entry.param_path(controller.param_path());
            }
            if let Some(hint) = controller.hint() {
                entry.hint(hint);
            }
            for (value, title) in controller.labels() {
                entry.label(*value, title);
            }
            let mask = |group: u8| {
                (0..16_u8)
                    .filter(|&channel| controller.applies_on(group, channel))
                    .fold(0_u16, |mask, channel| mask | 1 << channel)
            };
            if (0..16).any(|group| mask(group) != u16::MAX) {
                for group in 0..16 {
                    entry.only_on(group, mask(group));
                }
            }
        }
    }
}

/// Returns who the rig's responder says it is.
pub(crate) fn identity() -> Identity {
    Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    }
}

/// Returns what the initiator announces, with `max_sysex` and `output_path`.
pub(crate) fn announced(max_sysex: u32, output_path: u8) -> Discovery {
    Discovery {
        identity: Identity {
            model: 2,
            ..identity()
        },
        categories: Categories::PROFILES,
        max_sysex,
        output_path,
    }
}

/// What a responder sent: each SysEx with its group.
pub(crate) type Sent = Vec<(u8, Vec<u8>)>;

/// A responder and the device that it replies for.
#[derive(Debug)]
pub(crate) struct Rig {
    pub(crate) responder: Responder,
    pub(crate) device: TestDevice,
}

impl Rig {
    /// Returns a rig for function block 0 on group 0, with a product instance
    /// id.
    pub(crate) fn new(device: TestDevice) -> Rig {
        let mut config = Config::new(identity());
        config.function_block = Some(0);
        config.product_instance_id = Some("UNIT-0001".into());
        Rig::with(config, device)
    }

    /// Returns a rig as [`Rig::new`] does, whose device reports its control
    /// changes and notes in a MIDI Message Report.
    pub(crate) fn reporting(device: TestDevice) -> Rig {
        let mut rig = Rig::new(device);
        let mut config = rig.responder.config().clone();
        config.report = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
        rig.responder = Responder::new(config, 0x5EED_0001).expect("a valid configuration");
        rig
    }

    /// Returns a rig with `config`.
    pub(crate) fn with(config: Config, device: TestDevice) -> Rig {
        Rig {
            responder: Responder::new(config, 0x5EED_0001).expect("a valid configuration"),
            device,
        }
    }

    /// Passes the bytes of `message` to the responder, and returns what it
    /// sent.
    pub(crate) fn send(&mut self, message: Message<'_>) -> Sent {
        let mut bytes = Vec::new();
        message
            .write(&mut bytes)
            .expect("a message that can be written");
        self.send_bytes(message.group, &bytes)
    }

    /// Passes `sysex` to the responder on `group`, and returns what it sent,
    /// with the beginning and the end of each report of no data that the
    /// device took, as a device sends them.
    pub(crate) fn send_bytes(&mut self, group: u8, sysex: &[u8]) -> Sent {
        let mut sent = Vec::new();
        let before = self.device.reports.len();
        self.responder.receive(
            group,
            sysex,
            &mut self.device,
            &mut |group, bytes: &[u8]| {
                sent.push((group, bytes.to_vec()));
            },
        );
        if !self.device.busy {
            for request in &self.device.reports[before..] {
                if request.is_empty() {
                    for message in [request.begin(), request.end()] {
                        let mut bytes = Vec::new();
                        message.write(&mut bytes).expect("a report's message");
                        sent.push((message.group, bytes));
                    }
                }
            }
        }
        sent
    }

    /// Calls the responder's tick, and returns what it sent.
    pub(crate) fn tick(&mut self) -> Sent {
        let mut sent = Vec::new();
        self.responder
            .tick(&self.device, &mut |group, bytes: &[u8]| {
                sent.push((group, bytes.to_vec()));
            });
        sent
    }

    /// Returns a message from the initiator to the responder, on group 0.
    pub(crate) fn to_responder<'b>(&self, address: Address, body: Body<'b>) -> Message<'b> {
        Message::new(0, address, daw(), self.responder.muid(), body)
    }
}

/// Reads each SysEx that a responder sent, which must be MIDI-CI that follows
/// the rules.
pub(crate) fn read(sent: &Sent) -> Vec<Message<'_>> {
    sent.iter()
        .map(|(group, bytes)| {
            let message = Message::read(*group, bytes).expect("a message that can be read");
            assert_eq!(message.check_rules(), Ok(()), "{message:?}");
            message
        })
        .collect()
}
