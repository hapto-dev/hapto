//! The computer's MIDI devices, played into and out of the plugin.
//!
//! The app opens the inputs and outputs that the author's filters pass. The
//! inputs are merged on group 1, as a host merges them, and each output gets
//! every message that the plugin sends. The open devices follow the system's
//! list and the filters as they change. A line tells the author each device
//! that opens, leaves, closes or fails to open, a direction whose filter
//! passes no device, and MIDI that was dropped. The app prints the lines,
//! and the dev host shows them in its Activity log too.
//!
//! For a plugin that replies to MIDI-CI, the app also opens the output that
//! pairs with each open input ([`Device::pair_among`]), whatever the outputs'
//! filter says, unless the author's filter of MIDI-CI's outputs refuses it.
//! It sends each reply to the output that pairs with the input that its
//! inquiry came on, if that filter passes the output ([`Routes`]). A line
//! says where each input's replies go, or why they go nowhere.
//!
//! The app's own endpoint, when the author asks for one ([`Offer`]), is one
//! more input and output that no filter decides. The app opens its input
//! for a plugin that takes MIDI, and its output for one that sends MIDI or
//! replies to MIDI-CI, and the two pair with each other.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use hapto_host::{MAX_EVENTS, Plugin};
use hapto_midi_devices::{
    Device, DeviceId, Devices, Direction, InputSlot, Inputs, InputsReader, MidiApi, OpenDevices,
    OpenError, OutputSlot, Outputs, OutputsWriter,
};

use crate::block::Dropped;
use crate::endpoint::{Endpoint, Offer, RESEARCH};
use crate::routes::{self, Pair, RepliesSaid, Routes};
use crate::routing::{Filters, MidiCiOutputs, plan};

/// How many packets each input holds between two blocks, beyond which they
/// are dropped and counted.
///
/// A block's worth, which holds whole the longest SysEx that a plugin reads.
/// With more, one input's SysEx could fill the block's list and leave another
/// keyboard's note-off no room.
const ROOM: usize = MAX_EVENTS;

/// How many events each output holds before sending: two blocks of the most
/// that a block sends, because a block's events wait for their frames' times
/// while the next block's arrive.
const OUT_ROOM: usize = 2 * MAX_EVENTS;

/// How long a device that left is kept from opening again, while the
/// system's list may still show it.
///
/// It outlasts the list's reads at 0.5, 1.5 and 3.5 seconds after a change,
/// but not its last read, at 7.5 seconds.
const LEFT_WAIT: Duration = Duration::from_secs(5);

/// How often a device that passes its filter but did not open is tried
/// again, such as one that another app held and has let go of.
const RETRY: Duration = Duration::from_secs(1);

/// How often the app reads the system's list again while it offers an
/// endpoint, because CoreMIDI may list another copy's endpoint a moment
/// after its source and destination.
const REFRESH: Duration = Duration::from_secs(1);

/// How often the app looks at what its MIDI dropped, so a line says each
/// kind at most once in this time and not once a block.
const DROPS_LOOK: Duration = Duration::from_secs(1);

/// The app's MIDI devices, on the main thread.
#[derive(Debug)]
pub(crate) struct Midi {
    devices: Devices,
    /// The app's own endpoint, if the author asked for one.
    endpoint: Option<Offer>,
    /// The devices that the system lists, without the endpoints of the
    /// app's other copies, then the endpoint's input and output while it is
    /// made, which the app follows.
    all: Vec<Device>,
    /// The system's list as [`all`](Self::all) was read from it, whose
    /// change, a device's new name among them, has the app read it again.
    seen: Vec<Device>,
    /// When the list is read again while the app offers an endpoint.
    next_refresh: Instant,
    /// The inputs that a stream reads while one plays, if the plugin takes
    /// MIDI.
    inputs: Option<Inputs>,
    /// The outputs that a stream writes to while one plays, if the plugin
    /// sends MIDI.
    outputs: Option<Outputs>,
    /// What the last line for each device said.
    said: Said,
    /// The devices that left and when, kept from opening while the list might
    /// still show them.
    departed: Vec<(DeviceId, Instant)>,
    /// When the devices that pass and did not open are tried again.
    retry: Retry,
    /// What the stream's MIDI drops, and each kind's count that a line last
    /// said.
    dropped: Option<(Arc<Dropped>, [u64; 4])>,
    /// When the counts are next looked at.
    next_drops: Instant,
    /// The line that last said that no input passes its filter, and the
    /// same for the outputs, until one passes.
    none: [Option<String>; 2],
    /// Whether the next tick reads the system's list, whether or not it
    /// changed.
    rescan: bool,
    /// Whether the next tick calls the filters again, because a result
    /// changed.
    refilter: bool,
    /// The lines since the last [`take_lines`](Self::take_lines).
    lines: Vec<String>,
    filters: Filters,
    /// Which outputs that pair with open inputs open and get MIDI-CI's
    /// replies. The app calls it only for a plugin that replies to MIDI-CI.
    ci_outputs: MidiCiOutputs,
    takes: bool,
    sends: bool,
    /// Where the player sends the plugin's MIDI and MIDI-CI's replies, which
    /// say whether the plugin replies to MIDI-CI.
    routes: Arc<Routes>,
    /// Where the last line said each open input's MIDI-CI replies go.
    replies_said: RepliesSaid,
    /// The plugin's name, for the lines.
    name: &'static str,
}

impl Midi {
    /// Reads the system's list for a plugin that `takes` MIDI or `sends` it,
    /// and opens nothing yet.
    ///
    /// The list is read through `api`, or through the best API that the
    /// computer has if `api` is `None`, and a line names the API. The devices
    /// that `filters` pass open later.
    ///
    /// # Errors
    ///
    /// Returns an error, with the reason, if the computer can't reach devices
    /// through `api`.
    pub(crate) fn new(
        name: &'static str,
        takes: bool,
        sends: bool,
        filters: Filters,
        api: Option<MidiApi>,
    ) -> anyhow::Result<Midi> {
        let devices = match api {
            None => Devices::new(),
            Some(api) => Devices::with_api(api)
                .with_context(|| format!("{name}: MIDI devices through {api}"))?,
        };
        let lines = devices
            .api()
            .map(|api| format!("{name}: MIDI devices through {api}"))
            .into_iter()
            .collect();
        Ok(Midi {
            all: devices.all().to_vec(),
            seen: devices.all().to_vec(),
            next_refresh: Instant::now() + REFRESH,
            devices,
            endpoint: None,
            inputs: None,
            outputs: None,
            said: Said::default(),
            departed: Vec::new(),
            retry: Retry::default(),
            dropped: None,
            next_drops: Instant::now(),
            none: [None, None],
            rescan: false,
            refilter: false,
            lines,
            filters,
            ci_outputs: MidiCiOutputs::default(),
            takes,
            sends,
            routes: Arc::new(Routes::new(false)),
            replies_said: RepliesSaid::default(),
            name,
        })
    }

    /// Returns the app's MIDI for plugin `P`, or `None` for a plugin that
    /// takes and sends no MIDI. It is [`with_midi_ci`](Self::with_midi_ci),
    /// with `ci_outputs`, for a plugin that names a MIDI-CI identity and
    /// takes MIDI, which replies to MIDI-CI, and
    /// [`with_endpoint`](Self::with_endpoint) when the author asked for
    /// `endpoint`, named `midi_name` unless it names itself.
    ///
    /// # Errors
    ///
    /// Returns an error, with the reason, if the computer can't reach devices
    /// through `api`.
    pub(crate) fn for_plugin<P: Plugin>(
        filters: Filters,
        ci_outputs: MidiCiOutputs,
        api: Option<MidiApi>,
        endpoint: Option<&Endpoint>,
        midi_name: &str,
    ) -> anyhow::Result<Option<Midi>> {
        let (takes, sends) = (P::INFO.midi_input, P::INFO.midi_output);
        if !takes && !sends {
            return Ok(None);
        }
        let mut midi = Midi::new(P::INFO.name, takes, sends, filters, api)?;
        if takes && P::MIDI_CI.is_some() {
            midi = midi.with_midi_ci(ci_outputs);
        }
        if let Some(endpoint) = endpoint {
            let info = endpoint.info::<P>(midi_name);
            let research = info.identity == RESEARCH;
            midi = midi.with_endpoint(Offer::new(P::INFO.name, info, endpoint.fixes_its_id()));
            if research {
                midi.lines.push(format!(
                    "{}: the MIDI 2.0 endpoint declares the manufacturer ID 0x7D, which MIDI \
                     keeps for research and development and off products that ship, so give \
                     the plugin a MIDI-CI identity, or the endpoint one, before it ships",
                    P::INFO.name
                ));
            }
        }
        Ok(Some(midi))
    }

    /// Returns the app's MIDI with `offer`, the app's own endpoint, among
    /// its devices.
    pub(crate) fn with_endpoint(mut self, (offer, line): (Offer, String)) -> Midi {
        self.lines.push(line);
        self.endpoint = Some(offer);
        self.refresh(Instant::now());
        self
    }

    /// Reads the devices that the app follows again at `now`: the system's
    /// list, without the endpoints of the app's other copies, then the
    /// endpoint's input and output while it is made. Returns whether they
    /// changed.
    fn refresh(&mut self, now: Instant) -> bool {
        let listed = self.devices.all();
        let all = followed(listed, self.endpoint.as_ref());
        self.seen = listed.to_vec();
        self.next_refresh = now + REFRESH;
        let changed = all != self.all;
        self.all = all;
        changed
    }

    /// Returns whether `device` is the input or output of the app's own
    /// endpoint, which no filter decides.
    fn is_own(&self, device: &Device) -> bool {
        self.endpoint
            .as_ref()
            .is_some_and(|offer| offer.is_own(device))
    }

    /// Returns the app's own endpoint, if the author asked for one.
    #[cfg(test)]
    pub(crate) fn endpoint(&self) -> Option<&Offer> {
        self.endpoint.as_ref()
    }

    /// Returns the app's MIDI for a plugin that replies to MIDI-CI, which
    /// opens the output that pairs with each open input, and sends each
    /// reply there, if `ci_outputs` passes that output.
    pub(crate) fn with_midi_ci(mut self, ci_outputs: MidiCiOutputs) -> Midi {
        self.routes = Arc::new(Routes::new(true));
        self.ci_outputs = ci_outputs;
        self
    }

    /// Returns where the player sends the plugin's MIDI and MIDI-CI's
    /// replies, which follow the devices as they open and close.
    pub(crate) fn routes(&self) -> Arc<Routes> {
        Arc::clone(&self.routes)
    }

    /// Opens the devices that the filters pass again for a new stream, and
    /// returns the stream's reader and writer.
    ///
    /// An older stream's devices close first, because WinMM lets one opener
    /// at a time hold a device.
    pub(crate) fn streams(&mut self) -> (Option<InputsReader>, Option<OutputsWriter>) {
        self.stop();
        let reader = self.takes.then(|| {
            let (inputs, reader) = hapto_midi_devices::inputs(ROOM);
            self.inputs = Some(inputs);
            reader
        });
        let writer = (self.sends || self.routes.replies()).then(|| {
            let (outputs, writer) = hapto_midi_devices::outputs(OUT_ROOM);
            self.outputs = Some(outputs);
            writer
        });
        let closed = self.follow_all();
        self.retry.after(Instant::now(), closed);
        (reader, writer)
    }

    /// Closes every device when the audio stops.
    ///
    /// The ports go back to other apps, and each output's thread ends the
    /// notes and pedals that its device holds as it closes. No line is
    /// printed, and the next stream opens the devices again without one.
    pub(crate) fn stop(&mut self) {
        drop(self.inputs.take());
        drop(self.outputs.take());
        self.routes.clear();
        self.dropped = None;
    }

    /// Reads what `dropped` counts for the stream that started last, and
    /// says each kind as its count moves.
    pub(crate) fn watch(&mut self, dropped: Arc<Dropped>) {
        self.dropped = Some((dropped, [0; 4]));
    }

    /// Opens the devices that were added or now pass, and closes the ones
    /// that were removed, left or no longer pass.
    ///
    /// Call it once per tick. Returns whether it followed the list and the
    /// filters, so that the devices or whether they are open may have
    /// changed.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let dropped = self.dropped.as_mut();
        let drops = look_at_drops(self.name, now, &mut self.next_drops, dropped);
        self.lines.extend(drops);
        let changes = if std::mem::take(&mut self.rescan) {
            self.devices.rescan()
        } else {
            self.devices.tick()
        };
        let refilter = std::mem::take(&mut self.refilter);
        let mut moved = !changes.is_empty() || refilter;
        if let Some(offer) = &mut self.endpoint {
            let (line, came_or_went) = offer.tick(now);
            self.lines.extend(line);
            moved |= came_or_went;
        }
        // A list that changed by a name alone, and a list whose other
        // copies' endpoints CoreMIDI lists late, are read again too.
        let due = self.endpoint.is_some() && now >= self.next_refresh;
        if moved || due || self.devices.all() != self.seen.as_slice() {
            moved |= self.refresh(now);
        }
        // A device that was added again, or whose wait is over, can open.
        let kept = self.departed.len();
        self.departed.retain(|(id, left)| {
            now.duration_since(*left) < LEFT_WAIT && !changes.added.iter().any(|d| d.id() == id)
        });
        moved |= self.departed.len() != kept;
        let mut left = Vec::new();
        if let Some(inputs) = &mut self.inputs {
            left.extend(inputs.tick());
        }
        if let Some(outputs) = &mut self.outputs {
            left.extend(outputs.tick());
        }
        for device in left {
            self.lines
                .push(format!("{}: {} left", self.name, line(&device)));
            self.said.forget(device.id());
            // The endpoint's devices open again as soon as it is made again.
            if !self.is_own(&device) {
                self.departed.push((device.id().clone(), now));
            }
            moved = true;
        }
        moved |= self.retry.is_due(now);
        if !moved {
            return false;
        }
        let closed = self.follow_all();
        self.retry.after(now, closed);
        true
    }

    /// Opens the inputs and outputs that pass and aren't open, closes the
    /// ones that no longer pass or aren't listed, and sets the routes to
    /// match. Returns whether a device that passes is still not open.
    ///
    /// The inputs go first, because an output that pairs with an open input
    /// may open for MIDI-CI's replies.
    fn follow_all(&mut self) -> bool {
        let inputs_closed = self.follow_inputs();
        let outputs_closed = self.follow_outputs();
        self.route();
        inputs_closed || outputs_closed
    }

    /// Opens and closes the inputs, as [`follow_all`](Self::follow_all)
    /// says.
    fn follow_inputs(&mut self) -> bool {
        let Some(inputs) = &mut self.inputs else {
            return false;
        };
        let takes = passes(&self.endpoint, &*self.filters.inputs);
        let listed = listed(&self.all, &self.departed, Direction::Input, &takes);
        let [none_in, _] = &mut self.none;
        say_none(
            self.name,
            Direction::Input,
            &listed,
            none_in,
            &mut self.lines,
        );
        follow(self.name, &listed, inputs, &mut self.said, &mut self.lines)
    }

    /// Opens and closes the outputs, as [`follow_all`](Self::follow_all)
    /// says.
    ///
    /// First it stores routes that leave out each output that closes, so a
    /// device that opens in that output's slot gets nothing that the old
    /// routes send there.
    ///
    /// An output that stays open for MIDI-CI's replies alone closes too, and
    /// opens again. The plugin's note-offs no longer go there, and only a
    /// close ends the notes that the plugin holds on it.
    fn follow_outputs(&mut self) -> bool {
        if self.outputs.is_none() {
            return false;
        }
        let paired = self.paired_outputs();
        let all = &self.all;
        let sends_to = passes(&self.endpoint, &*self.filters.outputs);
        if self.sends {
            let listed = listed(all, &self.departed, Direction::Output, &sends_to);
            let [_, none_out] = &mut self.none;
            say_none(
                self.name,
                Direction::Output,
                &listed,
                none_out,
                &mut self.lines,
            );
        }
        let sends = self.sends;
        let wanted = |device: &Device| routes::opens(device, sends, &sends_to, &paired);
        let listed = listed(all, &self.departed, Direction::Output, &wanted);
        let staying: Vec<DeviceId> = listed
            .iter()
            .filter(|&&(_, passes)| passes)
            .map(|(device, _)| device.id().clone())
            .collect();
        let (own, pairs) = self.plan(Some(&staying));
        let left = self.routes.left_out_of(&own);
        self.routes.store(own, &pairs);
        let Some(outputs) = &mut self.outputs else {
            return false;
        };
        for id in &staying {
            if outputs.slot(id).is_some_and(|slot| left.contains(&slot)) {
                outputs.close(id);
            }
        }
        follow(self.name, &listed, outputs, &mut self.said, &mut self.lines)
    }

    /// Returns the outputs that the app opens as pairs of the open inputs,
    /// for a plugin that replies to MIDI-CI, as [`routes::pairs_to_open`]
    /// works them out.
    fn paired_outputs(&self) -> Vec<DeviceId> {
        match &self.inputs {
            Some(inputs) if self.routes.replies() => {
                let ci_outputs = passes(&self.endpoint, &*self.ci_outputs.0);
                routes::pairs_to_open(inputs.devices(), &self.all, &self.departed, &ci_outputs)
            }
            _ => Vec::new(),
        }
    }

    /// Returns the routes for the open devices, as [`routes::own`] and
    /// [`routes::pairs`] work them out, leaving out each output that
    /// `staying` doesn't hold when it is given.
    fn plan(&self, staying: Option<&[DeviceId]>) -> (Vec<OutputSlot>, Vec<Pair<'_>>) {
        let Some(outputs) = &self.outputs else {
            return (Vec::new(), Vec::new());
        };
        let open_outputs: Vec<(OutputSlot, &Device)> = outputs
            .devices()
            .filter(|device| staying.is_none_or(|staying| staying.contains(device.id())))
            .filter_map(|device| Some((outputs.slot(device.id())?, device)))
            .collect();
        let sends_to = passes(&self.endpoint, &*self.filters.outputs);
        let own_midi = routes::own(&open_outputs, self.sends, &sends_to);
        let open_inputs: Vec<(InputSlot, &Device)> = match &self.inputs {
            Some(inputs) if self.routes.replies() => inputs
                .devices()
                .filter_map(|device| Some((inputs.slot(device.id())?, device)))
                .collect(),
            _ => Vec::new(),
        };
        let ci_outputs = passes(&self.endpoint, &*self.ci_outputs.0);
        let pairs = routes::pairs(
            &open_inputs,
            &open_outputs,
            &self.all,
            &self.departed,
            &ci_outputs,
        );
        (own_midi, pairs)
    }

    /// Stores the routes for the open devices, and adds a line for each
    /// input whose MIDI-CI replies now go somewhere else.
    fn route(&mut self) {
        if self.outputs.is_none() {
            self.routes.clear();
            return;
        }
        let mut said = std::mem::take(&mut self.replies_said);
        let (own, pairs) = self.plan(None);
        let lines = said.lines(self.name, &pairs);
        self.routes.store(own, &pairs);
        drop(pairs);
        self.replies_said = said;
        self.lines.extend(lines);
    }

    /// Returns the lines since the last call, for the app to print.
    pub(crate) fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }
}

/// A device as the dev host's MIDI tab shows it.
#[cfg(hapto_dev_host)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The device.
    pub(crate) device: Device,
    /// Whether its filter passes it.
    pub(crate) wanted: bool,
    /// Whether it is open now.
    pub(crate) open: bool,
    /// Why it did not open, for one that its filter passes.
    pub(crate) why: Option<String>,
}

#[cfg(hapto_dev_host)]
impl Midi {
    /// Returns each device that the system lists in a direction that the
    /// plugin uses, inputs first, with whether its filter passes it and
    /// whether it is open. A device has a reason why it is not open only
    /// while a stream plays its direction, because no device opens
    /// otherwise.
    pub(crate) fn listed(&self) -> Vec<Listed> {
        let mut shown = Vec::new();
        let ways = [
            (Direction::Input, self.takes, &self.filters.inputs),
            (Direction::Output, self.sends, &self.filters.outputs),
        ];
        for (direction, used, filter) in ways {
            if !used {
                continue;
            }
            let open: Option<Vec<&DeviceId>> = match direction {
                Direction::Input => self.inputs.as_ref().map(open_ids),
                Direction::Output => self.outputs.as_ref().map(open_ids),
            };
            for (device, wanted) in listed(&self.all, &self.departed, direction, &**filter) {
                let is_open = open
                    .as_ref()
                    .is_some_and(|open| open.contains(&device.id()));
                let why = (wanted && !is_open && open.is_some())
                    .then(|| self.said.failure(device.id()))
                    .flatten();
                shown.push(Listed {
                    device: device.clone(),
                    wanted,
                    open: is_open,
                    why,
                });
            }
        }
        shown
    }

    /// Reads the system's list at the next tick, whether or not it changed,
    /// and follows it.
    pub(crate) fn rescan(&mut self) {
        self.rescan = true;
    }

    /// Calls the filters again at the next tick, because a result changed,
    /// and opens and closes devices to match.
    pub(crate) fn refilter(&mut self) {
        self.refilter = true;
    }
}

/// Returns whether `device` is the input or output of `endpoint`, the app's
/// own, which every filter passes.
fn own(endpoint: &Option<Offer>, device: &Device) -> bool {
    endpoint.as_ref().is_some_and(|offer| offer.is_own(device))
}

/// Returns the devices that the app follows of `listed`, the system's list:
/// all but the endpoints of the app's other copies, then the input and
/// output of `endpoint`, the app's own, while it is made.
fn followed(listed: &[Device], endpoint: Option<&Offer>) -> Vec<Device> {
    let Some(offer) = endpoint else {
        return listed.to_vec();
    };
    let copies = hapto_midi_devices::endpoint_devices(listed, &offer.copies());
    listed
        .iter()
        .filter(|device| !copies.contains(device))
        .chain(offer.devices())
        .cloned()
        .collect()
}

/// Returns a filter that passes what `filter` passes and the input and
/// output of `endpoint`, the app's own, whatever `filter` says.
fn passes<'a>(
    endpoint: &'a Option<Offer>,
    filter: &'a (dyn Fn(&Device) -> bool + Send + Sync),
) -> impl Fn(&Device) -> bool + 'a {
    move |device| own(endpoint, device) || filter(device)
}

/// Returns the ids of the devices that `ends` holds open.
#[cfg(hapto_dev_host)]
fn open_ids(ends: &impl OpenDevices) -> Vec<&DeviceId> {
    ends.devices().map(Device::id).collect()
}

/// When the devices that pass but did not open are tried again, a second
/// after the last try, while there are some.
#[derive(Debug, Default)]
struct Retry(Option<Instant>);

impl Retry {
    /// Schedules the next try a second after a try at `now`, if `refused`
    /// says that a device that passes is still not open, or no try if not.
    fn after(&mut self, now: Instant, refused: bool) {
        self.0 = refused.then(|| now + RETRY);
    }

    /// Returns whether a try is due by `now`.
    fn is_due(&self, now: Instant) -> bool {
        self.0.is_some_and(|at| now >= at)
    }
}

/// Returns the lines of [`drop_lines`] for the stream's `dropped` counts, if
/// the look that `next` paces is due by `now`, and paces the next look a
/// second later.
///
/// Returns no line when the look isn't due, or when no stream plays.
fn look_at_drops(
    name: &str,
    now: Instant,
    next: &mut Instant,
    dropped: Option<&mut (Arc<Dropped>, [u64; 4])>,
) -> Vec<String> {
    if now < *next {
        return Vec::new();
    }
    *next = now + DROPS_LOOK;
    dropped.map_or_else(Vec::new, |(dropped, said)| {
        drop_lines(name, dropped.counts(), said)
    })
}

/// Returns each device of `direction` in `devices`, with whether `filter`
/// passes it.
///
/// A device in `departed` is left out, because it left and closed then, so
/// it is neither opened nor named as one that the filter doesn't pass.
fn listed<'a>(
    devices: &'a [Device],
    departed: &[(DeviceId, Instant)],
    direction: Direction,
    filter: &dyn Fn(&Device) -> bool,
) -> Vec<(&'a Device, bool)> {
    devices
        .iter()
        .filter(|device| device.direction() == direction)
        .filter(|device| !departed.iter().any(|(id, _)| id == device.id()))
        .map(|device| (device, filter(device)))
        .collect()
}

/// Opens the `listed` devices that pass and aren't open, and closes the open
/// ones that don't pass or aren't listed, with a line for each. Returns
/// whether a device that passes is still not open.
///
/// Devices match by id, whatever their names.
fn follow(
    name: &str,
    listed: &[(&Device, bool)],
    ends: &mut impl OpenDevices,
    said: &mut Said,
    lines: &mut Vec<String>,
) -> bool {
    let keyed: Vec<(DeviceId, bool)> = listed
        .iter()
        .map(|&(device, passes)| (device.id().clone(), passes))
        .collect();
    let open: Vec<Device> = ends.devices().cloned().collect();
    let open_ids: Vec<DeviceId> = open.iter().map(|device| device.id().clone()).collect();
    let (to_open, to_close) = plan(&keyed, &open_ids);
    for id in &to_close {
        if let Some(device) = open.iter().find(|device| device.id() == id)
            && ends.close(device.id())
        {
            lines.push(format!("{name}: {} closed", line(device)));
            said.forget(id);
        }
    }
    let mut closed = false;
    for id in &to_open {
        if let Some(&(device, _)) = listed.iter().find(|(device, _)| device.id() == id) {
            let opened = ends.open(device);
            closed |= opened.is_err();
            said.open(name, device, opened, lines);
        }
    }
    closed
}

/// Returns the line that says no device of `direction` passes its filter,
/// naming the `listed` ones, or `None` if one passes.
fn none_passes(name: &str, direction: Direction, listed: &[(&Device, bool)]) -> Option<String> {
    if listed.iter().any(|&(_, passes)| passes) {
        return None;
    }
    let (way, kind) = match direction {
        Direction::Input => ("MIDI in reads", "input"),
        Direction::Output => ("MIDI out goes to", "output"),
    };
    if listed.is_empty() {
        return Some(format!(
            "{name}: {way} no device: the system lists no MIDI {kind}"
        ));
    }
    let names: Vec<&str> = listed.iter().map(|(device, _)| device.name()).collect();
    Some(format!(
        "{name}: {way} no device: its filter passes none of {}",
        names.join(", ")
    ))
}

/// Adds the line of [`none_passes`] to `lines` unless `said` holds it
/// already, and keeps what it said.
fn say_none(
    name: &str,
    direction: Direction,
    listed: &[(&Device, bool)],
    said: &mut Option<String>,
    lines: &mut Vec<String>,
) {
    let line = none_passes(name, direction, listed);
    if line != *said {
        lines.extend(line.clone());
        *said = line;
    }
}

/// Returns a line for each kind of drop in `counts`, in the order of
/// [`Dropped`]'s fields, whose count passed the one in `said`, and keeps the
/// new counts in `said`.
fn drop_lines(name: &str, counts: [u64; 4], said: &mut [u64; 4]) -> Vec<String> {
    const WHY: [&str; 4] = [
        "in dropped so far: they came faster than the audio read them",
        "in dropped so far: they were past what a block holds",
        "out dropped so far: a device took them too slowly or refused them",
        "out dropped so far: MIDI 1.0 has no message for them",
    ];
    let mut lines = Vec::new();
    for ((count, said), why) in counts.into_iter().zip(said.iter_mut()).zip(WHY) {
        if count > *said {
            lines.push(format!("{name}: {count} MIDI messages {why}"));
            *said = count;
        }
    }
    lines
}

/// The last line said for each device, saying that it opened or why it
/// didn't.
///
/// A stream that starts again, or keeps failing to, says no new line.
#[derive(Debug)]
struct Said<K = DeviceId>(Vec<(K, Result<(), OpenError>)>);

impl<K> Default for Said<K> {
    fn default() -> Self {
        Said(Vec::new())
    }
}

impl Said {
    /// Adds to `lines` that `device` opened, or why it didn't, unless the
    /// last line for it said the same.
    fn open(
        &mut self,
        name: &str,
        device: &Device,
        opened: Result<(), OpenError>,
        lines: &mut Vec<String>,
    ) {
        if self.due(device.id(), opened) {
            lines.push(said(name, device, opened));
        }
    }
}

impl<K: PartialEq + Clone> Said<K> {
    /// Records `opened` as the last line for `id`, and returns whether it
    /// differs from the line before.
    fn due(&mut self, id: &K, opened: Result<(), OpenError>) -> bool {
        let due = !self.0.contains(&(id.clone(), opened));
        self.forget(id);
        self.0.push((id.clone(), opened));
        due
    }

    /// Forgets the last line for `id`, which closed or left with a line of
    /// its own.
    fn forget(&mut self, id: &K) {
        self.0.retain(|(said, _)| said != id);
    }

    /// Returns why `id` did not open, if the last line for it said so.
    #[cfg(hapto_dev_host)]
    fn failure(&self, id: &K) -> Option<String> {
        let (_, opened) = self.0.iter().find(|(said, _)| said == id)?;
        opened.as_ref().err().map(ToString::to_string)
    }
}

/// Returns the line for `device`, MIDI in from it or out to it.
fn line(device: &Device) -> String {
    match device.direction() {
        Direction::Input => format!("MIDI in from {}", device.name()),
        Direction::Output => format!("MIDI out to {}", device.name()),
    }
}

/// Returns the line that says `device` opened, or why it didn't.
fn said(name: &str, device: &Device, opened: Result<(), OpenError>) -> String {
    match opened {
        Ok(()) => format!("{name}: {}", line(device)),
        Err(why) => format!("{name}: {} did not open: {why}", line(device)),
    }
}

#[cfg(test)]
mod tests {
    use hapto_midi_devices::{Device, DeviceId, Direction, OpenDevices, OpenError};

    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use hapto_midi_devices::OutputSlot;

    use super::{
        Midi, RETRY, ROOM, Retry, Said, drop_lines, follow, listed, look_at_drops, none_passes,
        own, passes,
    };
    use crate::block::Dropped;
    use crate::endpoint::Offer;
    use crate::routes;
    use crate::routing::{Filters, MidiCiOutputs};

    /// Returns the app's MIDI for a plugin that takes MIDI, sends none and
    /// replies to MIDI-CI, with filters that pass no device, on the
    /// system's list.
    fn replying() -> Midi {
        let filters = Filters {
            inputs: Arc::new(|_| false),
            outputs: Arc::new(|_| false),
        };
        Midi::new("Test", true, false, filters, None)
            .expect("the list reads")
            .with_midi_ci(MidiCiOutputs(Arc::new(|_| false)))
    }

    /// A dump of a synth's patches may be as long as a plugin reads, and a
    /// reader sends a SysEx on unfinished once its input has room for less
    /// than a device's largest buffer, 172 packets.
    #[test]
    fn an_input_holds_whole_the_longest_sysex_that_a_plugin_reads() {
        let packets = hapto_host::midi::SYSEX_BYTES.div_ceil(6);
        assert!(packets + 172 <= ROOM, "{packets} packets in {ROOM}");
    }

    #[test]
    fn a_plugin_that_replies_but_sends_no_midi_gets_a_writer_for_its_replies() {
        let mut midi = replying();
        let (reader, writer) = midi.streams();
        assert!(reader.is_some());
        assert!(writer.is_some(), "the paired outputs need a writer");
        midi.stop();
    }

    #[test]
    fn a_stream_that_stops_leaves_no_route() {
        let mut midi = replying();
        let _streams = midi.streams();
        let slot = |index| OutputSlot::new(index).expect("a slot");
        midi.routes().set([slot(3)], []);
        assert!(!midi.routes().is_clear());
        midi.stop();
        assert!(midi.routes().is_clear());
    }

    #[test]
    fn a_direction_whose_filter_passes_no_device_says_so_and_names_them() {
        let synth = Device::for_tests("Synth", Direction::Output);
        let port = Device::for_tests("Port", Direction::Output);
        let line = none_passes(
            "Probe",
            Direction::Output,
            &[(&synth, false), (&port, false)],
        );
        assert_eq!(
            line.as_deref(),
            Some("Probe: MIDI out goes to no device: its filter passes none of Synth, Port")
        );
        let passes = none_passes(
            "Probe",
            Direction::Output,
            &[(&synth, false), (&port, true)],
        );
        assert_eq!(passes, None);
        assert_eq!(
            none_passes("Synth", Direction::Input, &[]).as_deref(),
            Some("Synth: MIDI in reads no device: the system lists no MIDI input")
        );
    }

    #[test]
    fn a_device_kept_out_after_it_left_is_neither_listed_nor_named() {
        let keys = Device::for_tests("Keys", Direction::Input);
        let pads = Device::for_tests("Pads", Direction::Input);
        let departed = [(keys.id().clone(), Instant::now())];
        // The only device just left, under a filter that passes every one.
        let every = |_: &Device| true;
        let only = listed(
            std::slice::from_ref(&keys),
            &departed,
            Direction::Input,
            &every,
        );
        assert_eq!(only, []);
        assert_eq!(
            none_passes("Synth", Direction::Input, &only).as_deref(),
            Some("Synth: MIDI in reads no device: the system lists no MIDI input")
        );
        // Beside it, a device that the filter doesn't pass.
        let not_pads = |device: &Device| device.name() != "Pads";
        let both = [keys.clone(), pads.clone()];
        let listed = listed(&both, &departed, Direction::Input, &not_pads);
        assert_eq!(listed, [(&pads, false)]);
        assert_eq!(
            none_passes("Synth", Direction::Input, &listed).as_deref(),
            Some("Synth: MIDI in reads no device: its filter passes none of Pads")
        );
    }

    #[test]
    fn each_kind_of_drop_is_said_once_until_its_count_moves() {
        let mut said = [0; 4];
        assert!(drop_lines("Synth", [0; 4], &mut said).is_empty());
        let lines = drop_lines("Synth", [3, 0, 0, 7], &mut said);
        assert_eq!(
            lines,
            [
                "Synth: 3 MIDI messages in dropped so far: they came faster than the audio read them",
                "Synth: 7 MIDI messages out dropped so far: MIDI 1.0 has no message for them",
            ]
        );
        assert!(
            drop_lines("Synth", [3, 0, 0, 7], &mut said).is_empty(),
            "no move"
        );
        let again = drop_lines("Synth", [3, 1, 2, 7], &mut said);
        assert_eq!(again.len(), 2, "{again:?}");
    }

    #[test]
    fn the_drops_are_looked_at_once_a_second_at_most() {
        let start = Instant::now();
        let mut next = start;
        let counts = Arc::new(Dropped::default());
        let mut dropped = Some((Arc::clone(&counts), [0; 4]));
        let mut look =
            |after: Duration| look_at_drops("Synth", start + after, &mut next, dropped.as_mut());
        assert!(look(Duration::ZERO).is_empty(), "nothing dropped yet");
        // Half a second after the look, a block drops three messages.
        counts.block.fetch_add(3, Ordering::Relaxed);
        assert!(look(Duration::from_millis(500)).is_empty(), "not yet due");
        assert!(look(Duration::from_millis(999)).is_empty(), "not yet due");
        assert_eq!(
            look(Duration::from_secs(1)),
            ["Synth: 3 MIDI messages in dropped so far: they were past what a block holds"]
        );
        assert!(look(Duration::from_secs(3)).is_empty(), "said once");
    }

    #[test]
    fn a_refused_device_is_tried_a_second_later_until_every_one_opens() {
        let start = Instant::now();
        let mut retry = Retry::default();
        assert!(!retry.is_due(start), "nothing refused");
        retry.after(start, true);
        let before = start + RETRY - Duration::from_millis(1);
        assert!(!retry.is_due(before), "before its second");
        assert!(retry.is_due(start + RETRY), "at its second");
        // The try at that second opened every device.
        retry.after(start + RETRY, false);
        let later = start + Duration::from_secs(3600);
        assert!(!retry.is_due(later), "never, once every device is open");
    }

    /// Devices that open unless another app holds them.
    #[derive(Default)]
    struct Ends {
        open: Vec<Device>,
        held: Vec<DeviceId>,
    }

    impl OpenDevices for Ends {
        fn devices(&self) -> impl Iterator<Item = &Device> {
            self.open.iter()
        }

        fn open(&mut self, device: &Device) -> Result<(), OpenError> {
            if self.held.contains(device.id()) {
                return Err(OpenError::InUse);
            }
            self.open.push(device.clone());
            Ok(())
        }

        fn close(&mut self, id: &DeviceId) -> bool {
            let before = self.open.len();
            self.open.retain(|device| device.id() != id);
            self.open.len() != before
        }

        fn tick(&mut self) -> Vec<Device> {
            Vec::new()
        }
    }

    #[test]
    fn a_device_that_another_app_holds_is_tried_until_it_opens() {
        let keys = Device::for_tests("Keys", Direction::Input);
        let pads = Device::for_tests("Pads", Direction::Input);
        let drums = Device::for_tests("Drums", Direction::Input);
        let mut ends = Ends {
            held: vec![keys.id().clone()],
            ..Ends::default()
        };
        let mut said = Said::default();
        // The filter passes the keys and the pads, not the drums.
        let listed = [(&keys, true), (&pads, true), (&drums, false)];
        let mut lines = Vec::new();
        assert!(
            follow("Test", &listed, &mut ends, &mut said, &mut lines),
            "the keys"
        );
        assert_eq!(ends.open, std::slice::from_ref(&pads));
        assert!(
            lines.contains(&"Test: MIDI in from Pads".to_owned()),
            "{lines:?}"
        );
        assert_eq!(lines.len(), 2, "and why the keys did not open: {lines:?}");
        lines.clear();
        assert!(
            follow("Test", &listed, &mut ends, &mut said, &mut lines),
            "still held"
        );
        assert!(lines.is_empty(), "a refusal is said once: {lines:?}");
        ends.held.clear();
        assert!(
            !follow("Test", &listed, &mut ends, &mut said, &mut lines),
            "all open"
        );
        assert_eq!(ends.open, [pads, keys]);
        assert_eq!(lines, ["Test: MIDI in from Keys"]);
    }

    #[test]
    fn a_device_is_said_open_or_refused_once_until_it_changes() {
        let mut said = Said::<&str>::default();
        let keys = "Keys";
        assert!(said.due(&keys, Ok(())), "opened: said");
        assert!(
            !said.due(&keys, Ok(())),
            "open again with the next stream: not"
        );
        assert!(said.due(&keys, Err(OpenError::InUse)), "refused: said");
        assert!(
            !said.due(&keys, Err(OpenError::InUse)),
            "refused again: not"
        );
        said.forget(&keys);
        assert!(
            said.due(&keys, Ok(())),
            "after it left or closed: said again"
        );
    }

    /// Returns an endpoint named "Test Endpoint" whose input and output no
    /// system holds.
    fn endpoint() -> (Offer, [Device; 2]) {
        let device = |direction| Device::for_tests("Test Endpoint", direction);
        let devices = [device(Direction::Input), device(Direction::Output)];
        let info = hapto_midi_devices::EndpointInfo::new(
            "Test Endpoint",
            "test",
            hapto_midi_devices::Identity::default(),
        );
        (Offer::for_tests("Test", info, devices.clone()), devices)
    }

    #[test]
    fn the_endpoints_input_and_output_open_whatever_the_filters_say() {
        let (offer, _) = endpoint();
        let filters = Filters {
            inputs: Arc::new(|_| false),
            outputs: Arc::new(|_| false),
        };
        let mut midi = Midi::new("Test", true, true, filters, None)
            .expect("the list reads")
            .with_endpoint((offer, "made".to_owned()));
        assert!(midi.endpoint().is_some());
        let _streams = midi.streams();
        // No system holds these devices, so they don't open, but the app
        // tries both, and no other device.
        let lines = midi.take_lines();
        let [through, made, input, output] = lines.as_slice() else {
            panic!("four lines: {lines:?}");
        };
        assert!(
            through.starts_with("Test: MIDI devices through"),
            "{through}"
        );
        assert_eq!(made, "made");
        assert!(input.starts_with("Test: MIDI in from Test Endpoint did not open"));
        assert!(output.starts_with("Test: MIDI out to Test Endpoint did not open"));
        midi.stop();
    }

    #[test]
    fn the_endpoints_input_pairs_with_its_output_whatever_the_filter_of_midi_cis_outputs_says() {
        let (offer, [input, output]) = endpoint();
        let keys = Device::for_tests("Keys", Direction::Output);
        let all = [keys, input.clone(), output.clone()];
        let endpoint = Some(offer);
        let refuses = |device: &Device| own(&endpoint, device);
        let paired = routes::pairs_to_open([&input], &all, &[], &refuses);
        assert_eq!(paired, [output.id().clone()]);
        assert!(!own(&endpoint, &all[0]), "a device of the system's");
        assert!(!own(&None, &input), "no endpoint");
    }

    #[test]
    fn a_filter_passes_the_endpoints_input_and_output_and_what_it_passes_itself() {
        let (offer, [input, output]) = endpoint();
        let keys = Device::for_tests("Keys", Direction::Input);
        let endpoint = Some(offer);
        let none = passes(&endpoint, &|_| false);
        assert!(none(&input) && none(&output));
        assert!(!none(&keys));
        let every = passes(&endpoint, &|_| true);
        assert!(every(&keys));
        let alone = passes(&None, &|_| false);
        assert!(!alone(&input), "no endpoint");
    }

    #[test]
    fn a_list_that_changed_is_read_again_at_the_next_tick() {
        let filters = Filters {
            inputs: Arc::new(|_| false),
            outputs: Arc::new(|_| false),
        };
        let mut midi = Midi::new("Test", true, false, filters, None).expect("the list reads");
        // A device that the list held when the app read it, which it holds
        // no more, as when a device is renamed.
        let gone = Device::for_tests("Gone", Direction::Input);
        midi.seen.push(gone.clone());
        midi.all.push(gone);
        midi.tick(Instant::now());
        assert_eq!(midi.all, midi.devices.all(), "read again");
    }

    #[cfg(windows)]
    #[test]
    fn the_endpoints_of_the_apps_other_copies_are_left_out() {
        use super::followed;

        let (offer, devices) = endpoint();
        // The client sides of virtual devices, as their ids hold them: the
        // second copy's, whose id the service keeps in lower case, and
        // another app's.
        let side = |id: &str| {
            let name = format!(r"\\?\swd#midisrv#midiu_apppub_{id}#{{e7cce071}}");
            Device::for_tests(&name, Direction::Input)
        };
        let keys = Device::for_tests("Keys", Direction::Input);
        let (copy, theirs) = (side("TEST-2"), side("theirs"));
        let listed = [keys.clone(), copy, theirs.clone()];
        let followed = followed(&listed, Some(&offer));
        let [input, output] = devices;
        assert_eq!(followed, [keys, theirs, input, output]);
    }
}
