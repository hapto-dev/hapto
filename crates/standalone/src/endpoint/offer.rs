//! The endpoint that the app offers while it runs, made again when the
//! system removes it, with a line for each change.

use std::time::{Duration, Instant};

use hapto_midi_devices::{Device, DeviceId, EndpointError, EndpointInfo, VirtualEndpoint};

/// The most copies of the app that offer an endpoint at once.
const COPIES: usize = 9;

/// The longest wait between two tries to make the endpoint.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// The endpoint that the app offers while it runs, made again when the
/// system removes it.
#[derive(Debug)]
pub(crate) struct Offer {
    /// The plugin's name, for the lines.
    name: &'static str,
    /// What the endpoint declares, with the first copy's product instance
    /// id.
    info: EndpointInfo,
    /// Whether the author gave the product instance id, which no copy then
    /// changes.
    fixed_id: bool,
    /// The endpoint, while the system holds it.
    live: Option<VirtualEndpoint>,
    /// The endpoint's input and output, while it is made.
    devices: Vec<Device>,
    /// The ids of every input and output that the endpoint has had, which
    /// stay the app's own while it is made again.
    ids: Vec<DeviceId>,
    /// When the next try to make it is due, and the wait after that one.
    retry: Option<(Instant, Duration)>,
    /// The line said last, so each change is said once.
    said: Option<String>,
}

impl Offer {
    /// Makes the endpoint that `info` declares for the plugin named `name`,
    /// and returns the offer with a line that says whether it was made.
    pub(crate) fn new(name: &'static str, info: EndpointInfo, fixed_id: bool) -> (Offer, String) {
        let mut offer = Offer {
            name,
            info,
            fixed_id,
            live: None,
            devices: Vec::new(),
            ids: Vec::new(),
            retry: None,
            said: None,
        };
        let line = offer.make(Instant::now(), Duration::from_secs(2));
        (offer, line.unwrap_or_default())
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
            said: None,
        }
    }

    /// Returns the endpoint's input and output, while it is made.
    pub(crate) fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// Returns the endpoint, while the system holds it.
    #[cfg(all(test, windows))]
    pub(crate) fn live(&self) -> Option<&VirtualEndpoint> {
        self.live.as_ref()
    }

    /// Returns whether `device` is the endpoint's input or output, now or
    /// before the system removed it.
    pub(crate) fn is_own(&self, device: &Device) -> bool {
        self.ids.contains(device.id())
    }

    /// Notes an endpoint that the system removed, and makes it again when a
    /// try is due by `now`. Returns a line for each change, and whether the
    /// endpoint came or went.
    pub(crate) fn tick(&mut self, now: Instant) -> (Option<String>, bool) {
        if self.live.as_ref().is_some_and(VirtualEndpoint::is_gone) {
            self.live = None;
            self.devices.clear();
            self.retry = Some((now + Duration::from_secs(1), Duration::from_secs(2)));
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
    /// `wait` if it failed for a reason that may pass. Returns a line if it
    /// says something new.
    fn make(&mut self, now: Instant, wait: Duration) -> Option<String> {
        let made = self.try_copies();
        let line = match made {
            Ok(endpoint) => {
                let line = format!(
                    "{}: offers the MIDI 2.0 endpoint {}, product instance id {}",
                    self.name,
                    endpoint.info().name,
                    endpoint.info().product_instance_id
                );
                self.devices = vec![endpoint.input().clone(), endpoint.output().clone()];
                for device in &self.devices {
                    if !self.ids.contains(device.id()) {
                        self.ids.push(device.id().clone());
                    }
                }
                self.live = Some(endpoint);
                self.retry = None;
                line
            }
            Err(why) => {
                self.retry = may_pass(&why).then(|| (now + wait, (wait * 2).min(LONGEST_WAIT)));
                format!("{}: offers no MIDI 2.0 endpoint, because {why}", self.name)
            }
        };
        self.say(line)
    }

    /// Makes the endpoint with each copy's product instance id until one
    /// isn't taken, or with the author's id alone.
    fn try_copies(&self) -> Result<VirtualEndpoint, EndpointError> {
        each_copy(&self.info, self.fixed_id, VirtualEndpoint::new)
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
/// `why`, as when the MIDI service hasn't started yet, or another copy of
/// the app ends.
pub(super) fn may_pass(why: &EndpointError) -> bool {
    use hapto_midi_devices::ApiError;
    match why {
        EndpointError::Api(api) => matches!(api, ApiError::ServiceOff | ApiError::TimedOut),
        EndpointError::Taken | EndpointError::Refused(_) => true,
        _ => false,
    }
}
