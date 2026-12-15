//! The endpoint that the app offers while it runs, made again when the
//! system removes it, with a line for each change.

use std::time::{Duration, Instant};

use hapto_midi_devices::{Device, DeviceId, EndpointError, EndpointInfo, VirtualEndpoint};

/// The most copies of the app that offer an endpoint at once.
const COPIES: usize = 9;

/// The wait before the second try to make the endpoint, after the first,
/// as the app starts, failed for a reason that may pass.
const FIRST_WAIT: Duration = Duration::from_secs(2);

/// The wait before the endpoint is made again after the system removed it,
/// and the wait after that try.
const AFTER_GONE: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(2));

/// The longest wait between two tries to make the endpoint.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// How many refusals in a row the app takes before it stops trying, because
/// a refusal that lasts would freeze the window at each try.
const REFUSALS: u32 = 3;

/// What the offer reads of a made endpoint, for which a test's own stands
/// in.
pub(crate) trait Made {
    /// Returns what the endpoint declares.
    fn info(&self) -> &EndpointInfo;
    /// Returns the endpoint's input and output.
    fn devices(&self) -> [&Device; 2];
    /// Returns whether the system has removed the endpoint.
    fn is_gone(&self) -> bool;
}

impl Made for VirtualEndpoint {
    fn info(&self) -> &EndpointInfo {
        VirtualEndpoint::info(self)
    }

    fn devices(&self) -> [&Device; 2] {
        [self.input(), self.output()]
    }

    fn is_gone(&self) -> bool {
        VirtualEndpoint::is_gone(self)
    }
}

/// What makes the endpoint from what it declares: [`VirtualEndpoint::new`],
/// or a test's own.
type Maker<E> = Box<dyn FnMut(EndpointInfo) -> Result<E, EndpointError>>;

/// The endpoint that the app offers while it runs, made again when the
/// system removes it.
pub(crate) struct Offer<E: Made = VirtualEndpoint> {
    /// The plugin's name, for the lines.
    name: &'static str,
    /// What the endpoint declares, with the first copy's product instance
    /// id.
    info: EndpointInfo,
    /// Whether the author gave the product instance id, which no copy then
    /// changes.
    fixed_id: bool,
    /// The endpoint, while the system holds it.
    live: Option<E>,
    /// The endpoint's input and output, while it is made.
    devices: Vec<Device>,
    /// The ids of every input and output that the endpoint has had, which
    /// stay the app's own while it is made again.
    ids: Vec<DeviceId>,
    /// When the next try to make it is due, and the wait after that one.
    retry: Option<(Instant, Duration)>,
    /// How many tries in a row the system refused.
    refusals: u32,
    /// The line said last, so each change is said once.
    said: Option<String>,
    maker: Maker<E>,
}

impl<E: Made> std::fmt::Debug for Offer<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offer")
            .field("info", &self.info)
            .field("made", &self.live.is_some())
            .field("retry", &self.retry)
            .finish_non_exhaustive()
    }
}

impl Offer {
    /// Makes the endpoint that `info` declares for the plugin named `name`,
    /// and returns the offer with a line that says whether it was made.
    pub(crate) fn new(name: &'static str, info: EndpointInfo, fixed_id: bool) -> (Offer, String) {
        let maker = Box::new(VirtualEndpoint::new);
        Offer::with_maker(name, info, fixed_id, maker, Instant::now())
    }

    /// Returns an offer whose endpoint has `devices` as its input and
    /// output, which no system holds, for the app's tests.
    #[cfg(test)]
    pub(crate) fn for_tests(name: &'static str, info: EndpointInfo, devices: [Device; 2]) -> Offer {
        Offer {
            name,
            info,
            fixed_id: false,
            live: None,
            ids: devices.iter().map(|device| device.id().clone()).collect(),
            devices: devices.to_vec(),
            retry: None,
            refusals: 0,
            said: None,
            maker: Box::new(|_| Err(EndpointError::NotOnThisSystem)),
        }
    }

    /// Returns the endpoint, while the system holds it.
    #[cfg(all(test, windows))]
    pub(crate) fn live(&self) -> Option<&VirtualEndpoint> {
        self.live.as_ref()
    }
}

impl<E: Made> Offer<E> {
    /// Makes the endpoint that `info` declares for the plugin named `name`
    /// with `maker`, at `now`, and returns the offer with a line that says
    /// whether it was made.
    pub(crate) fn with_maker(
        name: &'static str,
        info: EndpointInfo,
        fixed_id: bool,
        maker: Maker<E>,
        now: Instant,
    ) -> (Offer<E>, String) {
        let mut offer = Offer {
            name,
            info,
            fixed_id,
            live: None,
            devices: Vec::new(),
            ids: Vec::new(),
            retry: None,
            refusals: 0,
            said: None,
            maker,
        };
        let line = offer.make(now, FIRST_WAIT);
        (offer, line.unwrap_or_default())
    }

    /// Returns the endpoint's input and output, while it is made.
    pub(crate) fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// Returns whether `device` is the endpoint's input or output, now or
    /// before the system removed it.
    pub(crate) fn is_own(&self, device: &Device) -> bool {
        self.ids.contains(device.id())
    }

    /// Returns the product instance ids that the app's copies declare: the
    /// first copy's, and with `-2` to `-9` after it unless the author fixed
    /// it.
    pub(crate) fn copies(&self) -> Vec<String> {
        let base = &self.info.product_instance_id;
        let copies = if self.fixed_id { 1 } else { COPIES };
        (1..=copies)
            .map(|copy| {
                if copy == 1 {
                    base.clone()
                } else {
                    format!("{base}-{copy}")
                }
            })
            .collect()
    }

    /// Notes an endpoint that the system removed, and makes it again when a
    /// try is due by `now`. Returns a line for each change, and whether the
    /// endpoint came or went.
    pub(crate) fn tick(&mut self, now: Instant) -> (Option<String>, bool) {
        if self.live.as_ref().is_some_and(Made::is_gone) {
            self.live = None;
            self.devices.clear();
            self.refusals = 0;
            let (first, then) = AFTER_GONE;
            self.retry = Some((now + first, then));
            let line = format!(
                "{}: the MIDI 2.0 endpoint {} went, because the system's MIDI service removed it, \
                 so the app makes it again",
                self.name, self.info.name
            );
            return (self.say(line), true);
        }
        match self.retry {
            Some((due, wait)) if now >= due => {
                let line = self.make(now, wait);
                (line, self.live.is_some())
            }
            _ => (None, false),
        }
    }

    /// Tries to make the endpoint, for each copy's product instance id in
    /// turn while another endpoint has one, and schedules the next try after
    /// `wait` if it failed for a reason that may pass. A refusal stops the
    /// tries once [`REFUSALS`] came in a row. Returns a line if it says
    /// something new.
    fn make(&mut self, now: Instant, wait: Duration) -> Option<String> {
        let made = each_copy(&self.info, self.fixed_id, &mut self.maker);
        let line = match made {
            Ok(endpoint) => {
                let line = format!(
                    "{}: offers the MIDI 2.0 endpoint {}, product instance id {}",
                    self.name,
                    endpoint.info().name,
                    endpoint.info().product_instance_id
                );
                self.devices = endpoint.devices().map(Device::clone).to_vec();
                for device in &self.devices {
                    if !self.ids.contains(device.id()) {
                        self.ids.push(device.id().clone());
                    }
                }
                self.live = Some(endpoint);
                self.retry = None;
                self.refusals = 0;
                line
            }
            Err(why) => {
                if matches!(why, EndpointError::Refused(_)) {
                    self.refusals = self.refusals.saturating_add(1);
                }
                let stops = self.refusals >= REFUSALS;
                self.retry =
                    (may_pass(&why) && !stops).then(|| (now + wait, (wait * 2).min(LONGEST_WAIT)));
                if stops {
                    format!(
                        "{}: offers no MIDI 2.0 endpoint, because {why}, and tries no more after \
                         {REFUSALS} refusals",
                        self.name
                    )
                } else {
                    format!("{}: offers no MIDI 2.0 endpoint, because {why}", self.name)
                }
            }
        };
        self.say(line)
    }

    /// Returns `line` if it differs from the line said last, and keeps it.
    fn say(&mut self, line: String) -> Option<String> {
        (self.said.as_ref() != Some(&line)).then(|| {
            self.said = Some(line.clone());
            line
        })
    }
}

/// Calls `make` with `info` for each copy's product instance id in turn,
/// `info`'s own and then with `-2` to `-9` after it, while `make` returns
/// that the id is taken, and returns what it returned last. With a
/// `fixed_id`, the author's, it calls `make` once.
pub(super) fn each_copy<T>(
    info: &EndpointInfo,
    fixed_id: bool,
    mut make: impl FnMut(EndpointInfo) -> Result<T, EndpointError>,
) -> Result<T, EndpointError> {
    let copies = if fixed_id { 1 } else { COPIES };
    let mut tried = info.clone();
    let mut made = Err(EndpointError::Taken);
    for copy in 1..=copies {
        if copy > 1 {
            tried.product_instance_id = format!("{}-{copy}", info.product_instance_id);
        }
        made = make(tried.clone());
        if made.as_ref().err() != Some(&EndpointError::Taken) {
            break;
        }
    }
    made
}

/// Returns whether the endpoint may be made later after it failed for
/// `why`, as when the MIDI service hasn't started yet, another copy of the
/// app ends, or the system refused it for now.
pub(super) fn may_pass(why: &EndpointError) -> bool {
    use hapto_midi_devices::ApiError;
    match why {
        EndpointError::Api(api) => matches!(api, ApiError::ServiceOff | ApiError::TimedOut),
        EndpointError::Taken | EndpointError::Refused(_) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
