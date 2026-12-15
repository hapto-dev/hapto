//! The app's own endpoints, which Windows MIDI Services offers to other apps
//! as virtual devices.
//!
//! The service makes two endpoints for a virtual device. Only the app that
//! made the device opens the device side, and other apps list and open the
//! client side, whose id holds the product instance id after
//! `midiu_apppub_`. The device lasts while the app's connection to the device
//! side is open, and its inputs and outputs share that connection.
//!
//! Microsoft's API replies for the device, on its device side, to an
//! Endpoint Discovery and to a Function Block Discovery for a block that the
//! device has, from the configuration that made it, and keeps them from the
//! connection. Every other message reaches the connection's handler, which
//! replies to a Stream Configuration Request through [`Replies`] and keeps
//! every UMP Stream message from the inputs.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::bindings::{
    MidiDeclaredDeviceIdentity, MidiDeclaredEndpointInfo, MidiEndpointConnection,
    MidiFunctionBlock, MidiFunctionBlockDirection, MidiFunctionBlockRepresentsMidi10Connection,
    MidiFunctionBlockUIHint, MidiGroup, MidiVirtualDevice, MidiVirtualDeviceCreationConfig,
};
use super::connections::{self, Share};
use super::detect::{Detected, detect};
use super::endpoints::{Place, Route};
use super::{ready, watch};
use crate::endpoint::stream::Replies;
use crate::endpoint::{BlockDirection, EndpointError, EndpointInfo, own_key};
use crate::id::{Device, DeviceId};

/// How many characters of a product instance id Windows MIDI Services keeps
/// in a virtual device's id, in lower case.
const KEPT: usize = 32;

/// What comes before the product instance id in the id of a virtual
/// device's client side, which other apps list.
const CLIENT_SIDE: &str = "midiu_apppub_";

/// Returns `id` as Windows MIDI Services keeps a product instance id in a
/// virtual device's id: its first 32 characters, in lower case.
pub(crate) fn kept_id(id: &str) -> String {
    id.chars()
        .take(KEPT)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Returns the product instance id that the id of `device` holds, as
/// Windows MIDI Services keeps it, when `device` is a virtual device's
/// client side or one of its WinMM ports.
pub(crate) fn listed_product_instance_id(device: &Device) -> Option<String> {
    let id = device.id().as_str().to_ascii_lowercase();
    let (_, rest) = id.split_once(CLIENT_SIDE)?;
    let (key, _) = rest.split_once('#')?;
    Some(key.to_owned())
}

/// How long a new endpoint waits for the list to hold its client side.
const LISTED: std::time::Duration = std::time::Duration::from_secs(2);

/// The app's own endpoints, made or gone, for the life of the process.
///
/// A gone endpoint stays, so the lists leave out its client side until the
/// service has removed it.
static OWN: Mutex<Vec<Arc<Own>>> = Mutex::new(Vec::new());

/// What the backend keeps of one of the app's own endpoints.
#[derive(Debug)]
struct Own {
    /// The endpoint's product instance id.
    key: String,
    /// What the client side's id holds, in lower case.
    client: String,
    /// Where the endpoint's devices are in the service.
    place: Place,
    /// Whether the list has held the client side.
    seen: AtomicBool,
    /// Whether the endpoint was dropped.
    dropped: AtomicBool,
}

impl Own {
    /// Returns whether the endpoint is still there: not dropped, and not
    /// gone from the list once the list held it.
    fn is_there(&self) -> bool {
        !self.dropped.load(Ordering::Acquire)
            && (self.is_listed() || !self.seen.load(Ordering::Acquire))
    }

    /// Returns whether the list holds the client side now, and notes it if
    /// so.
    fn is_listed(&self) -> bool {
        let listed = watch::has_endpoint(|id| self.names(id));
        if listed {
            self.seen.store(true, Ordering::Release);
        }
        listed
    }

    /// Returns whether `id`, an endpoint's id or a WinMM device's key, is
    /// the client side's.
    fn names(&self, id: &str) -> bool {
        id.to_ascii_lowercase().contains(&self.client)
    }
}

fn own() -> MutexGuard<'static, Vec<Arc<Own>>> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns whether `device`, in a list through either API, is the client
/// side of one of the app's own endpoints, which the app leaves out.
pub(crate) fn lists(device: &Device) -> bool {
    own().iter().any(|own| own.names(device.id().as_str()))
}

/// Returns where the app's own endpoint's device `id` is in the service, if
/// `id` names one that is there.
pub(super) fn place(id: &DeviceId) -> Option<Place> {
    let key = own_key(id)?;
    own()
        .iter()
        .rev()
        .find(|own| own.key == key && !own.dropped.load(Ordering::Acquire))
        .map(|own| own.place.clone())
}

/// Returns whether the app's own endpoint at `place` is still there, or
/// `None` if `place` is no own endpoint's.
pub(super) fn holds(place: &Place) -> Option<bool> {
    let own = own()
        .iter()
        .find(|own| own.place.arrival == place.arrival)
        .cloned()?;
    Some(own.is_there())
}

/// One of the app's own endpoints, a virtual device in the service, which the
/// service removes when this drops.
pub(crate) struct Endpoint {
    own: Arc<Own>,
    /// The share of the device side's connection that holds it open.
    share: Option<Share>,
    answers: Arc<Answers>,
    /// The device, which Microsoft's API calls with each message on the
    /// device side.
    _device: MidiVirtualDevice,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("own", &self.own)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// Makes the virtual device that `info` declares and opens its device
    /// side.
    ///
    /// The first endpoint in a process waits for the service as the first
    /// list does, and fails as it would.
    pub(crate) fn new(info: &EndpointInfo) -> Result<Endpoint, EndpointError> {
        let detected = detect().map_err(EndpointError::Api)?;
        ready(detected).map_err(EndpointError::Api)?;
        let key = info.product_instance_id.clone();
        let client = format!("midiu_apppub_{}#", key.to_ascii_lowercase());
        // A second device with an id that one has is refused, and every
        // device that the process makes after that refusal fails too, so the
        // id is checked first.
        let made = own()
            .iter()
            .any(|own| own.key == key && !own.dropped.load(Ordering::Acquire));
        if made || watch::has_endpoint(|id| id.to_ascii_lowercase().contains(&client)) {
            return Err(EndpointError::Taken);
        }
        let config = configuration(info).map_err(|step| {
            EndpointError::Refused(format!(
                "Windows MIDI Services' API refused {step} for the virtual device"
            ))
        })?;
        let device = detected.create_virtual_device(&config).ok_or_else(|| {
            EndpointError::Refused(
                "Windows MIDI Services made no virtual device and gave no reason".to_owned(),
            )
        })?;
        static ARRIVALS: AtomicU64 = AtomicU64::new(1 << 63);
        let own = Arc::new(Own {
            key,
            client,
            place: Place {
                endpoint: device.DeviceEndpointDeviceId(),
                route: Route::Own,
                arrival: ARRIVALS.fetch_add(1, Ordering::Relaxed),
            },
            seen: AtomicBool::new(false),
            dropped: AtomicBool::new(false),
        });
        // In the table before the device side opens, so no list ever holds
        // the client side.
        own_insert(&own);
        let answers = Arc::new(Answers::new(Replies::new(info), detected));
        let share = match connections::host(detected, &own.place, &device, Arc::clone(&answers)) {
            Ok(share) => share,
            Err(why) => {
                own.dropped.store(true, Ordering::Release);
                return Err(EndpointError::Refused(format!(
                    "Windows MIDI Services didn't open the virtual device's own side: {why}"
                )));
            }
        };
        // The client side comes about a fifth of a second after the device
        // side opens. Once the list has held it, its leaving says that the
        // service removed the endpoint.
        let start = std::time::Instant::now();
        while !own.is_listed() && start.elapsed() < LISTED {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(Endpoint {
            own,
            share: Some(share),
            answers,
            _device: device,
        })
    }

    /// Returns whether the service has removed the endpoint.
    pub(crate) fn is_gone(&self) -> bool {
        !self.own.is_there()
    }

    /// Returns the devices that the list holds for the client side, which
    /// the app's own lists leave out.
    pub(crate) fn others_devices(&self) -> Vec<Device> {
        watch::devices()
            .into_iter()
            .filter(|device| self.own.names(device.id().as_str()))
            .collect()
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.own.dropped.store(true, Ordering::Release);
        // The handler holds the answers, and the connection holds the
        // handler, so the connection is let go here to break the cycle.
        self.answers.close();
        // The connection closes, which removes the device, once no input or
        // output is left on it.
        drop(self.share.take());
    }
}

/// Keeps `own` in the table, in place of a gone endpoint with its id.
fn own_insert(own: &Arc<Own>) {
    let mut table = self::own();
    table.retain(|kept| kept.key != own.key);
    table.push(Arc::clone(own));
}

/// Returns the service's configuration of the virtual device that `info`
/// declares, or the part of it that the API didn't make.
///
/// The device declares the MIDI 2.0 Protocol alone and no jitter-reduction
/// timestamps, its blocks are static, and the service makes MIDI 1.0 ports
/// for it, which apps on WinMM open.
fn configuration(info: &EndpointInfo) -> Result<MidiVirtualDeviceCreationConfig, &'static str> {
    let declared = MidiDeclaredEndpointInfo::new().map_err(|_| "the declared endpoint info")?;
    declared.SetName(&info.name);
    declared.SetProductInstanceId(&info.product_instance_id);
    declared.SetSupportsMidi10Protocol(false);
    declared.SetSupportsMidi20Protocol(true);
    declared.SetSupportsReceivingJitterReductionTimestamps(false);
    declared.SetSupportsSendingJitterReductionTimestamps(false);
    declared.SetHasStaticFunctionBlocks(true);
    // Microsoft's API replies to a discovery of every block with as many as
    // this declares.
    let count = u8::try_from(info.blocks.len()).map_err(|_| "the count of function blocks")?;
    declared.SetDeclaredFunctionBlockCount(count);
    declared.SetSpecificationVersionMajor(1);
    declared.SetSpecificationVersionMinor(1);
    let identity = MidiDeclaredDeviceIdentity::new().map_err(|_| "the device identity")?;
    let [m1, m2, m3] = info.identity.manufacturer;
    identity.SetSystemExclusiveId(m1, m2, m3);
    let seven = |value: u16| ((value & 0x7F) as u8, (value >> 7 & 0x7F) as u8);
    let (family_lsb, family_msb) = seven(info.identity.family);
    identity.SetDeviceFamily(family_lsb, family_msb);
    let (model_lsb, model_msb) = seven(info.identity.model);
    identity.SetDeviceFamilyModelNumber(model_lsb, model_msb);
    let [r1, r2, r3, r4] = info.identity.revision;
    identity.SetSoftwareRevisionLevel(r1, r2, r3, r4);
    let config =
        MidiVirtualDeviceCreationConfig::CreateInstance(&info.name, &info.name, "", &declared)
            .map_err(|_| "the configuration")?;
    config.SetDeclaredDeviceIdentity(&identity);
    config.SetCreateOnlyUmpEndpoints(false);
    let blocks = config
        .FunctionBlocks()
        .ok_or("the list of function blocks")?;
    for (number, block) in (0_u8..).zip(&info.blocks) {
        let made = MidiFunctionBlock::new().map_err(|_| "a function block")?;
        made.SetNumber(number);
        made.SetName(&block.name);
        made.SetIsActive(true);
        made.SetDirection(match block.direction {
            BlockDirection::Input => MidiFunctionBlockDirection::BlockInput,
            BlockDirection::Output => MidiFunctionBlockDirection::BlockOutput,
            BlockDirection::Bidirectional => MidiFunctionBlockDirection::Bidirectional,
        });
        made.SetUIHint(match block.ui_hint {
            BlockDirection::Input => MidiFunctionBlockUIHint::Receiver,
            BlockDirection::Output => MidiFunctionBlockUIHint::Sender,
            BlockDirection::Bidirectional => MidiFunctionBlockUIHint::Bidirectional,
        });
        made.SetRepresentsMidi10Connection(MidiFunctionBlockRepresentsMidi10Connection::Not10);
        let group = MidiGroup::CreateInstance(block.first_group).map_err(|_| "a group")?;
        made.SetFirstGroup(&group);
        made.SetGroupCount(block.groups);
        made.SetMidiCIMessageVersionFormat(block.midi_ci_version);
        made.SetMaxSystemExclusive8Streams(0);
        blocks.Append(&made).map_err(|_| "a function block")?;
    }
    Ok(config)
}

/// What the device side's handler replies with, and the connection that it
/// replies on.
pub(super) struct Answers {
    replies: Replies,
    /// The timestamp that has the service send a message at once.
    now: u64,
    /// The device side's connection, from when it opens until the endpoint
    /// drops.
    connection: Mutex<Option<MidiEndpointConnection>>,
}

impl Answers {
    fn new(replies: Replies, detected: Detected) -> Answers {
        Answers {
            replies,
            now: detected.send_now(),
            connection: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<MidiEndpointConnection>> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the connection that the replies go out on.
    pub(super) fn open(&self, connection: &MidiEndpointConnection) {
        *self.lock() = Some(connection.clone());
    }

    /// Lets go of the connection, so nothing more goes out.
    fn close(&self) {
        self.lock().take();
    }

    /// Sends the replies to the packet `words`, each at once and in a send of
    /// its own.
    ///
    /// Thread: the API's.
    pub(super) fn answer(&self, words: [u32; 4]) {
        let connection = self.lock();
        let Some(connection) = connection.as_ref() else {
            return;
        };
        self.replies.answer(words, |packet| {
            connection.SendMultipleMessagesWordArray(self.now, 0, 4, &packet);
        });
    }
}
