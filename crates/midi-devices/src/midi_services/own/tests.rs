//! The tests of the app's own endpoint that need the Windows MIDI service.
//! `scripts/run-midi-services-tests.sh` runs them on a PC with Windows 11
//! 25H2 or later, from a folder with Microsoft's `Windows.Devices.Midi2.dll`.
//!
//! Another session on the service stands in for another app, such as a DAW,
//! on the client side. They check that:
//! - the service lists the endpoint to other apps, the app's own lists leave
//!   it out through either API, and it goes when it drops;
//! - another app discovers its name, product instance id, identity and
//!   function blocks, in the packets that the platform-neutral replies hold;
//! - a Stream Configuration Request gets one notification, and a discovery
//!   of a block that the endpoint lacks gets none;
//! - notes sent to the endpoint reach the app's input, with no UMP Stream
//!   message among them, and what the app sends reaches the other app and
//!   doesn't come back to the app;
//! - a second endpoint with a product instance id that one of the app's own
//!   or another app's device has is refused before the service gets it, and
//!   the next endpoint is still made;
//! - an endpoint whose product instance id the service cuts to 32
//!   characters is left out of the app's lists through either API, and
//!   other apps' lists hold it;
//! - each copy's id, from _1 to _9 after an id of 30 characters, is made, and
//!   an id that the service keeps the same as one that it has is taken;
//! - a gone endpoint's id hides no other app's later endpoint with that id;
//! - an id stays taken until the service has let a dropped endpoint's
//!   device go, and for good if the device never opened;
//! - a new endpoint can take a gone one's place while the app still holds
//!   that;
//! - a discovery of every block, before any endpoint discovery, gets every
//!   block;
//! - after the service restarts, the endpoint is gone and is made again,
//!   with an id that the service cuts.
//!
//! Four tests need no service: a product instance id kept as the service
//! keeps it, and read back from a device's id, the turn that one app at a
//! time takes to make a device, the wait after an app that ended in its turn,
//! and an endpoint that is there only while the list holds it.
//!
//! The service ends when it is asked twice for one id, so no test asks for
//! an id before Windows has let the last device with it go.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, MessageType};
use windows_core::{EventRevoker, Interface};

use super::super::bindings::{
    IMidiEndpointConnectionSource, IMidiMessageReceivedEventSource, MidiEndpointConnection,
    MidiSession,
};
use super::super::detect::{Detected, detect};
use super::super::endpoints::{Endpoint, Flow, Kind, Place, Route};
use super::super::watch;
use crate::backend_tests::read_until;
use crate::endpoint::stream::Replies;
use crate::outputs::Takes;
use crate::{
    BlockDirection, Devices, EndpointError, EndpointInfo, FunctionBlock, Identity, Instant,
    MidiApi, VirtualEndpoint, inputs, outputs,
};

/// How long the service may take to start again after a restart.
const SERVICE_START: Duration = Duration::from_secs(30);

/// Returns an endpoint named `name` whose product instance id is `id`, with a
/// block on group 1 that replies to MIDI-CI and one that sends on group 3.
fn info(name: &str, id: &str) -> EndpointInfo {
    let identity = Identity {
        manufacturer: [0x7D, 0, 0],
        family: 0x48,
        model: 2,
        revision: [0, 1, 2, 3],
    };
    let mut synth = FunctionBlock::new("Synth", 0, 1, BlockDirection::Bidirectional);
    synth.midi_ci_version = 2;
    EndpointInfo::new(name, id, identity)
        .with_block(synth)
        .with_block(FunctionBlock::new(
            "Arpeggiator",
            2,
            1,
            BlockDirection::Output,
        ))
}

/// Returns the id of the client side of the endpoint whose product instance
/// id is `id`, once the service lists it to other apps. The service keeps
/// the first 32 characters of the id, in lower case.
fn client_side(id: &str) -> String {
    let pattern = format!("midiu_apppub_{}#", super::kept_id(id));
    let mut found = None;
    wait_until("the service to list the endpoint", || {
        found = watch::devices()
            .into_iter()
            .filter_map(|device| watch::place(device.id()))
            .map(|place| place.endpoint)
            .find(|endpoint| endpoint.to_ascii_lowercase().contains(&pattern));
        found.is_some()
    });
    found.expect("listed")
}

/// A connection of the test's own to the endpoint's client side, in a
/// session of its own, as another app would open it.
struct Peer {
    connection: MidiEndpointConnection,
    detected: Detected,
    /// Every message that came, as its words.
    heard: Arc<Mutex<Vec<Vec<u32>>>>,
    /// The session that holds the connection.
    session: MidiSession,
}

impl Peer {
    fn new(endpoint: &str) -> Peer {
        let detected = detect().expect("this PC can use Windows MIDI Services");
        let session = detected.session("Hapto's tests").expect("a session");
        let connection = session
            .CreateEndpointConnection(endpoint)
            .expect("a connection");
        let heard = Arc::<Mutex<Vec<Vec<u32>>>>::default();
        let hearing = Arc::clone(&heard);
        connection
            .cast::<IMidiMessageReceivedEventSource>()
            .expect("a source")
            .MessageReceived(move |_, args| {
                if let Some(args) = args.as_ref() {
                    let mut words = [0; 4];
                    args.FillWordArray(0, &mut words);
                    let length = MessageType::of(words[0]).words();
                    lock(&hearing).push(words[..length].to_vec());
                }
            })
            .map(EventRevoker::into_token)
            .expect("a handler");
        assert!(connection.Open(), "the client side opens");
        let peer = Peer {
            connection,
            detected,
            heard,
            session,
        };
        // Every app on the client side hears every reply, and the service
        // discovers a new endpoint itself, so its replies are let pass
        // first.
        std::thread::sleep(Duration::from_secs(1));
        peer.heard_in_a_while();
        peer
    }

    /// Sends `words`, one whole message, now.
    fn send(&self, words: &[u32]) {
        let count = u32::try_from(words.len()).expect("a short message");
        let sent = self.connection.SendMultipleMessagesWordArray(
            self.detected.send_now(),
            0,
            count,
            words,
        );
        assert!(
            MidiEndpointConnection::SendMessageSucceeded(sent),
            "{sent:?}"
        );
    }

    /// Returns what came since the last call, once `done` accepts it.
    fn heard(&self, done: impl Fn(&[Vec<u32>]) -> bool) -> Vec<Vec<u32>> {
        let mut heard = Vec::new();
        wait_until("the other app to hear it", || {
            heard.extend(std::mem::take(&mut *lock(&self.heard)));
            done(&heard)
        });
        heard
    }

    /// Returns what comes within half a second.
    fn heard_in_a_while(&self) -> Vec<Vec<u32>> {
        std::thread::sleep(Duration::from_millis(500));
        std::mem::take(&mut *lock(&self.heard))
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let id = self
            .connection
            .cast::<IMidiEndpointConnectionSource>()
            .map(|source| source.ConnectionId());
        if let Ok(id) = id {
            self.session.DisconnectEndpointConnection(id);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the replies that `info`'s endpoint sends to `request`, as the
/// platform-neutral replies build them.
fn replies(info: &EndpointInfo, request: [u32; 4]) -> Vec<Vec<u32>> {
    let mut sent = Vec::new();
    Replies::new(info).answer(request, |packet| sent.push(packet.to_vec()));
    sent
}

#[test]
fn an_id_is_kept_as_the_service_keeps_it_and_read_back_from_a_devices_id() {
    use super::{kept_id, listed_product_instance_id};
    use crate::{Device, Direction};

    let long = "Hapto-Proof-Long-Product-Instance-Id-40c";
    assert_eq!(kept_id(long), "hapto-proof-long-product-instanc");
    assert_eq!(kept_id("short"), "short");
    // A client side through Windows MIDI Services, and a WinMM port of it.
    let client = r"wms:\?\swd#midisrv#midiu_apppub_hapto-proof-ports#{e7cce071}#0";
    let port = r"\?\swd#midisrv#MIDIU_APPPUB_Hapto-Proof-Ports#{e7cce071}#1";
    for id in [client, port] {
        let device = Device::for_tests(id, Direction::Input);
        assert_eq!(
            listed_product_instance_id(&device).as_deref(),
            Some("hapto-proof-ports")
        );
    }
    let keys = Device::for_tests("Keys", Direction::Input);
    assert_eq!(listed_product_instance_id(&keys), None);
}

/// Puts an endpoint with the id `id` in the backend's table, as if it was
/// made, and returns it.
fn made(id: &str) -> Arc<super::Own> {
    let own = Arc::new(super::Own {
        key: id.to_owned(),
        pattern: super::pattern(id),
        place: Place {
            endpoint: String::new(),
            route: Route::Own,
            arrival: u64::MAX,
        },
        arrival: Mutex::new(None),
        dropped: AtomicBool::new(false),
    });
    super::own_insert(&own);
    own
}

/// Adds the client side of the endpoint whose id is `id` to the list, as the
/// watcher does, and returns its own id, which takes it out again.
fn list_client_side(id: &str) -> String {
    let client = format!(r"\\?\swd#midisrv#midiu_apppub_{id}#{{guid}}");
    watch::change(|found| {
        found.endpoints.add(Endpoint {
            id: client.clone(),
            name: id.to_owned(),
            kind: Kind::Midi2(Flow::Both, Takes::Midi2),
            multi_client: true,
            arrival: u64::MAX,
        })
    });
    client
}

#[test]
fn an_endpoint_is_there_only_while_the_list_holds_it() {
    let own = made("hapto-staged");
    assert!(!own.is_there(), "no other app can open it yet");
    let client = list_client_side("hapto-staged");
    assert!(own.is_there(), "the list holds it");
    watch::change(|found| found.endpoints.remove(&client));
    assert!(!own.is_there(), "the service removed it");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_new_endpoint_takes_a_gone_ones_place_while_that_is_still_held() {
    let id = "hapto-own-replaced";
    wait_until_free(id);
    // What a restart of the service leaves of an endpoint that the app holds.
    let gone = made(id);
    let client = list_client_side(id);
    assert!(gone.is_there());
    watch::change(|found| found.endpoints.remove(&client));
    let new = VirtualEndpoint::new(info("Hapto Own Replaced", id)).expect("the new one is made");
    assert!(!gone.is_there());
    assert!(!new.is_gone());
}

/// Held by each test that takes the turn, which every app on the computer
/// shares.
static TURNS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_turn_that_an_app_ended_in_leaves_the_service_time_to_finish_its_device() {
    let _turns = TURNS.lock();
    // Windows treats a thread that ends in its turn as it does an app.
    std::thread::spawn(|| std::mem::forget(super::Turn::take()))
        .join()
        .expect("the thread ends in its turn");
    let start = std::time::Instant::now();
    let _turn = super::Turn::take().expect("the turn passes on");
    assert!(start.elapsed() >= super::ABANDONED);
}

#[test]
fn one_thread_at_a_time_has_the_turn_to_make_a_device() {
    let _turns = TURNS.lock();
    let turn = super::Turn::take().expect("the first turn");
    let (tell, told) = std::sync::mpsc::channel();
    let other = std::thread::spawn(move || {
        let turn = super::Turn::take();
        tell.send(turn.is_some()).expect("the test listens");
    });
    let early = told.recv_timeout(Duration::from_millis(200));
    assert!(early.is_err(), "the other thread waits: {early:?}");
    drop(turn);
    assert_eq!(told.recv(), Ok(true), "the other thread's turn comes");
    other.join().expect("the other thread ends");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn the_service_lists_the_endpoint_to_other_apps_and_the_apps_own_lists_leave_it_out() {
    let mut services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let mut winmm = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    let endpoint = VirtualEndpoint::new(info("Hapto Own List", "hapto-own-list"))
        .expect("the service makes the endpoint");
    let client = client_side("hapto-own-list");
    println!("the client side: {client}");
    // The service lists the endpoint in both directions, and makes MIDI 1.0
    // ports for it, but neither of the app's lists holds either.
    let named = |devices: &Devices| {
        devices
            .all()
            .iter()
            .filter(|device| device.name().starts_with("Hapto Own List"))
            .count()
    };
    for _ in 0..20 {
        services.tick();
        winmm.rescan();
        assert_eq!(named(&services), 0, "{:?}", services.all());
        assert_eq!(named(&winmm), 0, "{:?}", winmm.all());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!endpoint.is_gone());
    drop(endpoint);
    wait_until("the service to drop the endpoint", || {
        !watch::has_endpoint(|id| id == client)
    });
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn another_app_discovers_the_endpoint_as_it_declares_itself() {
    let declared = info("Hapto Own Discovery", "hapto-own-discovery");
    let _endpoint = VirtualEndpoint::new(declared.clone()).expect("the service makes it");
    let peer = Peer::new(&client_side("hapto-own-discovery"));
    // Every notification of an Endpoint Discovery, then every block's.
    let discovery = [0xF000_0101, 0x0000_001F, 0, 0];
    peer.send(&discovery);
    let expected = replies(&declared, discovery);
    let heard = peer.heard(|heard| heard.len() >= expected.len());
    assert_eq!(heard, expected);
    let blocks = [0xF010_FF03, 0, 0, 0];
    peer.send(&blocks);
    let expected = replies(&declared, blocks);
    let heard = peer.heard(|heard| heard.len() >= expected.len());
    assert_eq!(heard, expected);
    assert_eq!(peer.heard_in_a_while(), Vec::<Vec<u32>>::new(), "no more");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_stream_configuration_request_gets_one_notification_and_a_missing_block_none() {
    let _endpoint = VirtualEndpoint::new(info("Hapto Own Configuration", "hapto-own-config"))
        .expect("the service makes it");
    let peer = Peer::new(&client_side("hapto-own-config"));
    // MIDI 1.0 asked for, and MIDI 2.0 kept, with no timestamps.
    peer.send(&[0xF005_0100, 0, 0, 0]);
    let heard = peer.heard(|heard| !heard.is_empty());
    assert_eq!(heard, [vec![0xF006_0200, 0, 0, 0]]);
    peer.send(&[0xF010_0503, 0, 0, 0]);
    assert_eq!(peer.heard_in_a_while(), Vec::<Vec<u32>>::new());
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app() {
    let endpoint = VirtualEndpoint::new(info("Hapto Own Notes", "hapto-own-notes"))
        .expect("the service makes it");
    let (mut ins, mut reader) = inputs(1024);
    let (mut outs, mut writer) = outputs(1024);
    ins.open(endpoint.input()).expect("the input opens");
    outs.open(endpoint.output()).expect("the output opens");
    let peer = Peer::new(&client_side("hapto-own-notes"));
    // A request among two notes on group 3: the app reads the notes alone.
    let note = [0x4290_3C00, 0xC800_0000, 0, 0];
    let other = [0x4290_3E00, 0xC800_0000, 0, 0];
    peer.send(&note[..2]);
    peer.send(&[0xF005_0200, 0, 0, 0]);
    peer.send(&other[..2]);
    let read = read_until(&mut reader, |read| read.len() >= 2);
    let words: Vec<[u32; 4]> = read.iter().map(|event| event.words).collect();
    assert_eq!(words, [note, other]);
    assert_eq!(
        peer.heard(|heard| !heard.is_empty()),
        [vec![0xF006_0200, 0, 0, 0]]
    );
    // What the app sends goes out as it is, MIDI 2.0 on its group.
    let sent = [0x4190_4000, 0x8000_0000, 0, 0];
    writer.write(Instant::now(), 48_000.0, &[Event::new(0, sent)]);
    assert_eq!(peer.heard(|heard| !heard.is_empty()), [sent[..2].to_vec()]);
    // The device side doesn't hand the app back what it sent.
    std::thread::sleep(Duration::from_millis(300));
    let mut block = hapto_ump::EventList::with_capacity(64);
    reader.read(Instant::now(), 512, &mut block);
    assert_eq!(block.as_slice(), &[], "nothing came back");
    assert!(ins.close(endpoint.input().id()));
    assert!(outs.close(endpoint.output().id()));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused_first() {
    let first = VirtualEndpoint::new(info("Hapto Own Twice", "hapto-own-twice"))
        .expect("the service makes it");
    client_side("hapto-own-twice");
    assert_eq!(
        VirtualEndpoint::new(info("Hapto Own Twice", "hapto-own-twice")).err(),
        Some(EndpointError::Taken)
    );
    // The service never saw the second, so the process still makes devices,
    // which a refusal by the service would have stopped.
    let second = VirtualEndpoint::new(info("Hapto Own Twice", "hapto-own-twice-2"))
        .expect("another id is made");
    client_side("hapto-own-twice-2");
    drop((first, second));
    // A device that another app made stands in for a second copy of the app.
    let (_device, session, connection) =
        other_apps_device(&info("Hapto Own Other", "hapto-own-other"));
    client_side("hapto-own-other");
    assert_eq!(
        VirtualEndpoint::new(info("Hapto Own Other", "hapto-own-other")).err(),
        Some(EndpointError::Taken)
    );
    VirtualEndpoint::new(info("Hapto Own Other", "hapto-own-other-2"))
        .expect("the process still makes endpoints");
    session.DisconnectEndpointConnection(connection);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test, and an administrator, because it restarts the MIDI service"]
fn after_the_service_restarts_the_endpoint_is_gone_and_is_made_again() {
    // 40 characters, which the service cuts to 32.
    let id = "hapto-own-restart-product-instance-id-40";
    let declared = info("Hapto Own Restart", id);
    let endpoint = VirtualEndpoint::new(declared.clone()).expect("the service makes it");
    client_side(id);
    let (mut ins, _reader) = inputs(64);
    ins.open(endpoint.input()).expect("the input opens");
    let restarted = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Restart-Service midisrv -Force"])
        .status()
        .expect("PowerShell runs");
    assert!(restarted.success(), "the MIDI service restarts");
    wait_until("the endpoint to be gone", || endpoint.is_gone());
    wait_until("the tick to close its input", || !ins.tick().is_empty());
    drop(endpoint);
    // The service takes a moment to start again, so the endpoint is tried
    // until it is made.
    let start = std::time::Instant::now();
    let mut made = VirtualEndpoint::new(declared.clone());
    while made.is_err() && start.elapsed() < SERVICE_START {
        println!("not yet: {made:?}");
        std::thread::sleep(Duration::from_millis(500));
        made = VirtualEndpoint::new(declared.clone());
    }
    let again = made.expect("the endpoint is made again");
    let peer = Peer::new(&client_side(id));
    peer.send(&[0xF005_0200, 0, 0, 0]);
    assert_eq!(
        peer.heard(|heard| !heard.is_empty()),
        [vec![0xF006_0200, 0, 0, 0]]
    );
    ins.open(again.input()).expect("its input opens again");
}

/// Waits until Windows has let go of every device whose product instance id
/// the service keeps as it keeps `id`.
fn wait_until_free(id: &str) {
    wait_until("the service to let the id go", || {
        !super::is_held(&super::kept_id(id))
    });
}

/// Returns another app's virtual device, made with the configuration that
/// `info` declares, with its device side open in a session of the test's
/// own, and the session and the connection's id, which disconnect it.
fn other_apps_device(
    info: &EndpointInfo,
) -> (
    super::super::bindings::MidiVirtualDevice,
    MidiSession,
    windows_core::GUID,
) {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let config = super::configuration(info).unwrap_or_else(|part| panic!("the API made no {part}"));
    wait_until_free(&info.product_instance_id);
    let device = detected
        .create_virtual_device(&config)
        .expect("the service makes the other app's device");
    let session = detected.session("Hapto's tests").expect("a session");
    let connection = session
        .CreateEndpointConnection(&device.DeviceEndpointDeviceId())
        .expect("a connection to its device side");
    connection.AddMessageProcessingPlugin(&device);
    assert!(connection.Open(), "its device side opens");
    let id = connection
        .cast::<IMidiEndpointConnectionSource>()
        .expect("a connection's source")
        .ConnectionId();
    (device, session, id)
}

/// Returns the devices of `devices` whose id holds `part`, in lower case.
fn holding(devices: &Devices, part: &str) -> Vec<String> {
    devices
        .all()
        .iter()
        .filter(|device| device.id().as_str().to_ascii_lowercase().contains(part))
        .map(|device| device.id().as_str().to_owned())
        .collect()
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_endpoint_whose_id_the_service_cuts_is_left_out_of_the_apps_lists() {
    let id = "Hapto-Own-Long-Product-Instance-Id-40ch";
    assert_eq!(id.len(), 39);
    let endpoint = VirtualEndpoint::new(info("Hapto Own Long", id)).expect("the service makes it");
    let client = client_side(id);
    std::thread::sleep(Duration::from_secs(1));
    let services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend");
    let winmm = Devices::with_api(MidiApi::Winmm).expect("WinMM");
    let part = format!("midiu_apppub_{}#", super::kept_id(id));
    assert_eq!(holding(&services, &part), Vec::<String>::new());
    assert_eq!(holding(&winmm, &part), Vec::<String>::new());
    let others = endpoint.others_devices_for_tests();
    assert_eq!(others.len(), 2, "other apps' lists hold it: {others:?}");
    assert!(!endpoint.is_gone());
    drop(endpoint);
    wait_until("the service to drop the endpoint", || {
        !watch::has_endpoint(|listed| listed == client)
    });
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn each_copys_id_stays_its_own_past_the_services_cut_and_a_kept_one_is_taken() {
    // 30 characters, as the app makes an id, then its copies to _9.
    let base = "hapto-own-copies-thirty-chars-";
    assert_eq!(base.len(), 30);
    let mut copies = Vec::new();
    for copy in 1..=9 {
        let id = format!("{base}_{copy}");
        copies.push(VirtualEndpoint::new(info("Hapto Own Copies", &id)).expect("each copy's id"));
        client_side(&id);
    }
    // Ids that the service keeps the same as a copy's, which it would
    // refuse, and refusing would stop the process making devices: the first
    // copy's in upper case, and the last copy's with more after its 32nd
    // character.
    for kept_alike in [
        format!("{base}_1").to_ascii_uppercase(),
        format!("{base}_9xyz"),
    ] {
        assert_eq!(
            VirtualEndpoint::new(info("Hapto Own Copies", &kept_alike)).err(),
            Some(EndpointError::Taken),
            "{kept_alike}"
        );
    }
    VirtualEndpoint::new(info("Hapto Own Copies", "hapto-own-copies-next"))
        .expect("the process still makes endpoints");
    drop(copies);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_gone_endpoints_id_hides_no_other_apps_later_endpoint() {
    let id = "hapto-own-hidden";
    let endpoint = VirtualEndpoint::new(info("Hapto Own Mine", id)).expect("the service makes it");
    let client = client_side(id);
    drop(endpoint);
    wait_until("the service to drop the endpoint", || {
        !watch::has_endpoint(|listed| listed == client)
    });
    let (_device, session, connection) = other_apps_device(&info("Hapto Own Theirs", id));
    client_side(id);
    std::thread::sleep(Duration::from_secs(1));
    let services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend");
    let listed = holding(&services, "midiu_apppub_hapto-own-hidden#");
    session.DisconnectEndpointConnection(connection);
    assert!(
        !listed.is_empty(),
        "the app's list holds the other app's endpoint"
    );
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_id_whose_device_never_opened_stays_taken_so_the_next_copys_is_tried() {
    // A device whose device side never opened, as after a failure of the
    // connection. The service keeps it until the service restarts, so a run
    // after the first finds it there.
    let id = "hapto-own-orphan";
    if !super::is_held(id) {
        let detected = detect().expect("this PC can use Windows MIDI Services");
        let config = super::configuration(&info("Hapto Own Orphan", id))
            .unwrap_or_else(|part| panic!("the API made no {part}"));
        drop(detected.create_virtual_device(&config).expect("the device"));
        assert!(super::is_held(id), "Windows has the device");
    }
    assert_eq!(
        VirtualEndpoint::new(info("Hapto Own Orphan", id)).err(),
        Some(EndpointError::Taken),
        "taken, where asking for it would end the service"
    );
    let next = format!("{id}-2");
    wait_until_free(&next);
    VirtualEndpoint::new(info("Hapto Own Orphan", &next)).expect("the next copy's id is made");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_id_stays_taken_until_the_service_has_let_the_dropped_device_go() {
    let id = "hapto-own-leaving";
    wait_until_free(id);
    let declared = info("Hapto Own Leaving", id);
    let _devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let (_device, session, connection) = other_apps_device(&declared);
    let client = client_side(id);
    // On a thread of its own, because this returns only once the service has
    // let the device go. It stands in for another copy of the app that quits.
    let leaving = std::thread::spawn(move || session.DisconnectEndpointConnection(connection));
    wait_until("the list to drop the endpoint", || {
        !watch::has_endpoint(|listed| listed == client)
    });
    // The list lets go first. Asking now would end the service, so the test
    // stops here if Windows no longer has the device.
    assert!(super::is_held(id), "Windows still has the device");
    assert_eq!(
        VirtualEndpoint::new(declared.clone()).err(),
        Some(EndpointError::Taken)
    );
    leaving.join().expect("the device leaves");
    wait_until_free(id);
    VirtualEndpoint::new(declared).expect("the id is free again");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_discovery_of_every_block_first_gets_every_block() {
    let declared = info("Hapto Own Blocks First", "hapto-own-blocks-first");
    let _endpoint = VirtualEndpoint::new(declared.clone()).expect("the service makes it");
    let peer = Peer::new(&client_side("hapto-own-blocks-first"));
    let blocks = [0xF010_FF03, 0, 0, 0];
    peer.send(&blocks);
    let expected = replies(&declared, blocks);
    let heard = peer.heard(|heard| heard.len() >= expected.len());
    assert_eq!(heard, expected);
}
