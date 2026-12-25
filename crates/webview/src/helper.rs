//! The page's helper process on Linux. Each page is in a GTK plug inside its
//! host window, because a WebView that wry puts in an X11 window itself
//! (`build_as_child`) ends the process when it closes.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{DirBuilder, File, TryLockError};
use std::io::{self, BufReader, Read as _, Write as _};
use std::num::NonZeroU32;
use std::os::fd::{AsFd as _, AsRawFd as _};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gtk::gdk::{EventMask, Gravity};
use gtk::glib::{self, ControlFlow, IOCondition, SignalHandlerId, WeakRef};
use gtk::prelude::{
    Cast as _, CheckMenuItemExt as _, ContainerExt as _, EventControllerExt as _, GestureExt as _,
    GestureSingleExt as _, GtkMenuExt as _, GtkMenuItemExt as _, GtkSettingsExt as _,
    GtkWindowExt as _, MenuShellExt as _, ObjectExt as _, PlugExt as _, WidgetExt as _,
};
use hapto_bridge::MenuItem;
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilderExtUnix as _};
use x11rb::connection::Connection as _;
use x11rb::cookie::VoidCookie;
use x11rb::protocol::xproto::{self, ClientMessageEvent, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use crate::Asset;
use crate::wire::{
    self, Frame as _, FromHelper, HELPER, Menu, Open, PageId, Place, Request, Setup, Start,
};
use crate::wry_page;

/// The file in a data folder that the helper using it locks.
const LOCK: &str = "hapto-webview.lock";

/// The start of a temporary data folder's name ([`temporary_name`]).
const TEMPORARY: &str = "hapto-webview-";

/// The number of temporary folders that this process has made. Each folder's
/// name includes it, because two folders made in the same clock tick, as two
/// tests can make them, would otherwise get the same name.
static MADE: AtomicU64 = AtomicU64::new(0);

/// Runs the helper. It reads what every page of the plugin shares and the
/// page's files from the editors' socket, starts GTK, and runs GTK's main
/// loop, which opens and closes pages as the editors ask, until they shut
/// the socket.
pub fn run() -> ExitCode {
    let (to_editor, from_editor) = match connect() {
        Ok(connected) => connected,
        Err(error) => {
            eprintln!("{HELPER}: standard input isn't a socket from an editor: {error}");
            return ExitCode::FAILURE;
        }
    };
    match serve(&to_editor, from_editor) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            to_editor.send(&FromHelper::Stopped(reason));
            ExitCode::FAILURE
        }
    }
}

/// Returns two handles to the editors' socket, which is standard input: one
/// for writing and one for reading. Each is a duplicate with close-on-exec
/// set, and GLib starts the helper's children with `/dev/null` as their
/// standard input, so no child holds the socket.
///
/// # Errors
///
/// Returns why standard input isn't a socket that the helper can use.
fn connect() -> io::Result<(ToEditor, BufReader<UnixStream>)> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    // Fails unless standard input is a socket, as the editor makes it.
    socket.local_addr()?;
    let reading = socket.try_clone()?;
    Ok((ToEditor(Rc::new(socket)), BufReader::new(reading)))
}

/// Starts the pages from what the editor sent, and runs GTK's main loop until
/// the editors shut the socket.
///
/// # Errors
///
/// Returns why the helper couldn't start.
fn serve(to_editor: &ToEditor, mut from_editor: BufReader<UnixStream>) -> Result<(), String> {
    let (start, assets) = read_setup(&mut from_editor)?;
    let data = DataFolder::new(PathBuf::from(OsString::from_vec(start.folder)))?;
    start_gtk()?;
    let x = Rc::new(XConnection::connect()?);
    let keyboard = Rc::new(Keyboard::new(Rc::clone(&x)));
    // The reader thread writes a byte to `wake` after each request, so GTK's
    // main loop sleeps until there is one.
    let failed = |error: io::Error| format!("couldn't wake the helper's main loop: {error}");
    let (wake, woken) = UnixStream::pair().map_err(failed)?;
    wake.set_nonblocking(true).map_err(failed)?;
    woken.set_nonblocking(true).map_err(failed)?;
    let (requests, reader) = wire::read_on_a_thread(HELPER, from_editor, move || {
        // A full socket already wakes the main loop.
        let _ = (&wake).write(&[0]);
    })
    .map_err(|error| format!("the thread that reads the editors didn't start: {error}"))?;
    let pages = Pages {
        pages: HashMap::new(),
        context: WebContext::new(Some(data.path().to_owned())),
        assets,
        dev: start.dev,
        devtools: start.devtools,
        x,
        keyboard,
        to_editor: to_editor.clone(),
        requests,
    };
    pages.run(woken);
    drop(data);
    if let Ok(Err(error)) = reader.join() {
        eprintln!("{HELPER}: couldn't read what the editors sent: {error}");
    }
    Ok(())
}

/// The handle to the editors' socket that the helper writes its frames to.
///
/// Thread: GTK's main thread, the only one that sends.
#[derive(Clone)]
struct ToEditor(Rc<UnixStream>);

impl ToEditor {
    /// Sends `message`, and ignores a failed write, because a write fails
    /// only once the editors have gone, and the helper then exits when it
    /// reads the end of the socket.
    fn send(&self, message: &FromHelper) {
        let _ = message.write(&mut &*self.0);
    }
}

/// Reads what every page of the plugin shares, then the page's files. The
/// files live for as long as the process, because the helper serves one
/// plugin's page and then exits.
///
/// # Errors
///
/// Returns why the editor's frames couldn't be read.
fn read_setup(
    from_editor: &mut BufReader<UnixStream>,
) -> Result<(Start, &'static [Asset]), String> {
    let failed = |error: io::Error| format!("couldn't read what the editor sent: {error}");
    let Some(Setup::Start(start)) = Setup::read(from_editor).map_err(failed)? else {
        return Err("the editor didn't send what the pages share first".to_owned());
    };
    let files = (0..start.files)
        .map(|_| match Setup::read(from_editor).map_err(failed)? {
            Some(Setup::File { path, bytes }) => Ok(asset(path, bytes)),
            _ => Err("the editor sent fewer of the page's files than it said".to_owned()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((start, Box::leak(files.into_boxed_slice())))
}

/// Returns one of the page's files, kept for as long as the process.
fn asset(path: Cow<'static, str>, bytes: Cow<'static, [u8]>) -> Asset {
    Asset {
        path: Box::leak(path.into_owned().into_boxed_str()),
        bytes: Box::leak(bytes.into_owned().into_boxed_slice()),
    }
}

/// The folder where the helper's pages keep their data, and the lock that
/// the helper and WebKitGTK's own processes hold on it. WebKitGTK expects one
/// process alone to use a data folder, so a helper locks the plugin's folder.
/// One that can't, as when two hosts show the same plugin's page at once,
/// keeps its pages' data in a temporary folder of its own instead, which it
/// removes as it exits. WebKitGTK's network process may still write to that
/// folder after the helper has exited, so the next helper to make a
/// temporary folder removes those that no running helper uses.
enum DataFolder {
    Plugin { folder: PathBuf, _lock: File },
    Temporary { folder: PathBuf, _lock: File },
}

impl DataFolder {
    /// Locks the plugin's data folder `folder`, or makes a temporary folder
    /// when it can't.
    ///
    /// # Errors
    ///
    /// Returns why neither folder could be used.
    fn new(folder: PathBuf) -> Result<DataFolder, String> {
        let refused = match lock(&folder) {
            Ok(lock) => {
                return Ok(DataFolder::Plugin {
                    folder,
                    _lock: lock,
                });
            }
            Err(refused) => refused,
        };
        let (temporary, lock) = temporary_folder()?;
        eprintln!(
            "{HELPER}: {refused}, so these pages keep their data in {} until they close",
            temporary.display()
        );
        Ok(DataFolder::Temporary {
            folder: temporary,
            _lock: lock,
        })
    }

    fn path(&self) -> &Path {
        match self {
            DataFolder::Plugin { folder, .. } | DataFolder::Temporary { folder, .. } => folder,
        }
    }
}

impl Drop for DataFolder {
    fn drop(&mut self) {
        if let DataFolder::Temporary { folder, .. } = self {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Locks `folder` for this process and the processes that it starts. The
/// lock goes when the last of them exits, however it exits, because each
/// holds the returned file open. WebKitGTK's network process exits only
/// after the helper, and writes to the folder as it does. The lock's file is
/// made when the folder has none, so this is for a folder that the helper
/// uses itself, and [`left_behind`] checks another helper's.
///
/// # Errors
///
/// Returns why the folder couldn't be locked: another process holds it, or
/// its lock's file couldn't be opened or locked.
fn lock(folder: &Path) -> Result<File, String> {
    let path = folder.join(LOCK);
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| format!("couldn't open {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {
            // Without close-on-exec, WebKitGTK's processes, which GLib starts
            // with the helper's other descriptors, keep the file open. A lock
            // that only this process holds is the next best thing.
            let _ = rustix::io::fcntl_setfd(&file, rustix::io::FdFlags::empty());
            Ok(file)
        }
        Err(TryLockError::WouldBlock) => Err(format!(
            "another process uses the data folder {}",
            folder.display()
        )),
        Err(TryLockError::Error(error)) => {
            Err(format!("couldn't lock {}: {error}", path.display()))
        }
    }
}

/// Makes and locks a folder that only the user can open, below the user's
/// runtime folder, or below the temporary folder when that is unknown.
///
/// # Errors
///
/// Returns why the folder couldn't be made or locked.
fn temporary_folder() -> Result<(PathBuf, File), String> {
    let base = hapto_host::runtime_folder().unwrap_or_else(std::env::temp_dir);
    remove_left_behind(&base);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let count = MADE.fetch_add(1, Ordering::Relaxed);
    let name = temporary_name(std::process::id(), now, count);
    // The folder is made and locked under a name that no helper scans for,
    // and then renamed, because a helper that is removing left-behind
    // folders meanwhile would take a new, unlocked one for one of them. The
    // lock stays with the open file through the rename.
    let making = base.join(format!(".{name}"));
    DirBuilder::new()
        .mode(0o700)
        .create(&making)
        .map_err(|error| format!("couldn't make {}: {error}", making.display()))?;
    let folder = base.join(name);
    let made = lock(&making).and_then(|lock| {
        std::fs::rename(&making, &folder)
            .map(|()| lock)
            .map_err(|error| format!("couldn't rename {}: {error}", making.display()))
    });
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&making);
    }
    Ok((folder, made?))
}

/// Returns the name of the temporary folder that the process `process` makes
/// at the time `now`, in nanoseconds since the Unix epoch, as its folder
/// number `count`.
fn temporary_name(process: u32, now: u128, count: u64) -> String {
    format!("{TEMPORARY}{process}-{now}-{count}")
}

/// Whether `name` is a whole name that [`temporary_name`] makes. A name that
/// only starts like one may be a plugin's data folder, which is in the user's
/// runtime folder too when the user's data folder is unknown.
fn is_temporary_name(name: &str) -> bool {
    let Some(numbers) = name.strip_prefix(TEMPORARY) else {
        return false;
    };
    let numbers: Vec<&str> = numbers.split('-').collect();
    matches!(numbers[..], [process, now, count]
        if process.parse::<u32>().is_ok()
            && now.parse::<u128>().is_ok()
            && count.parse::<u64>().is_ok())
}

/// Removes each temporary folder in `base` that no running helper uses
/// ([`left_behind`]), such as the folder of a helper that was killed.
fn remove_left_behind(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let user = rustix::process::geteuid().as_raw();
    for entry in entries.flatten() {
        // When the runtime folder is unknown, `base` is the temporary folder,
        // which every user can write to. So an entry counts only if it is a
        // folder of this user's own, and a symlink doesn't, because another
        // user may make an entry with a temporary folder's name.
        let ours = entry.file_name().to_str().is_some_and(is_temporary_name)
            && entry
                .metadata()
                .is_ok_and(|metadata| metadata.is_dir() && metadata.uid() == user);
        // The owner of a folder without a lock file may be removing it at the
        // same time. Both removals can run at once, because std's
        // `remove_dir_all` skips an entry that the other removal deleted
        // first.
        if ours && let Some(_left) = left_behind(&entry.path()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// How a temporary folder that no running helper uses was left behind.
enum LeftBehind {
    /// No process held the folder's lock, as when its helper was killed.
    Unlocked {
        /// The folder's lock, which this process now holds.
        _lock: File,
    },
    /// The folder has no lock file. A helper makes the file before its folder
    /// gets its name, and deletes it only as it removes the folder. So the
    /// folder's owner is removing it, or an earlier removal stopped partway,
    /// as when WebKitGTK's network process wrote to the folder during it.
    NoLockFile,
}

/// Returns how the temporary folder `folder` was left behind. It returns
/// `None` when a process holds the folder's lock, or when its lock's file
/// can't be opened for a reason other than being missing, isn't a regular
/// file or can't be locked.
///
/// The lock's file is opened without being made, because a file made in a
/// folder that its owner is removing would make that removal fail. The open
/// doesn't follow a symlink or wait for a FIFO's reader, so a file that isn't
/// a helper's lock can't hold the helper up or lead it elsewhere.
fn left_behind(folder: &Path) -> Option<LeftBehind> {
    // For writing, as `lock` opens it: on NFS, Linux locks a file for one
    // process alone only when that process has it open for writing.
    let flags = OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match rustix::fs::open(folder.join(LOCK), flags, Mode::empty()) {
        Ok(file) => File::from(file),
        Err(Errno::NOENT) => return Some(LeftBehind::NoLockFile),
        Err(_) => return None,
    };
    if file.metadata().is_ok_and(|lock| lock.is_file()) && file.try_lock().is_ok() {
        Some(LeftBehind::Unlocked { _lock: file })
    } else {
        None
    }
}

/// GTK's font DPI at which WebKitGTK zooms no text, in GTK's units of 1/1024
/// of a dot per inch.
const UNSCALED_DPI: i32 = 96 * 1024;

/// Starts GTK on its X11 backend.
///
/// # Errors
///
/// Returns why GTK didn't start.
fn start_gtk() -> Result<(), String> {
    gtk::gdk::set_allowed_backends("x11");
    gtk::init().map_err(|error| format!("GTK did not start: {error}"))?;
    // WebKitGTK scales a page's text by GTK's font DPI divided by 96, and a
    // desktop raises that DPI with its scale. The page's zoom already applies
    // the host's scale, so without this the text would be scaled twice. A
    // setting made here outranks the desktop's.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_xft_dpi(UNSCALED_DPI);
    }
    // A host may destroy its window, and with it a page's plug, at any
    // moment, and GDK ends the process at an X error that no trap catches.
    // This trap is never popped, so it catches every X error that an inner
    // trap doesn't, and one host window can't end the pages in the others.
    gtk::gdk::error_trap_push();
    Ok(())
}

/// The helper's open pages, and what they share.
struct Pages {
    /// The open pages, which drop before the context that they share.
    pages: HashMap<PageId, OpenPage>,
    context: WebContext,
    assets: &'static [Asset],
    dev: Option<String>,
    devtools: bool,
    x: Rc<XConnection>,
    keyboard: Rc<Keyboard>,
    to_editor: ToEditor,
    requests: Receiver<Request<'static>>,
}

impl Pages {
    /// Runs GTK's main loop, which applies the editors' requests whenever
    /// `woken` is readable, until the editors shut the socket.
    fn run(mut self, woken: UnixStream) {
        glib::unix_fd_add_local(woken.as_raw_fd(), IOCondition::IN, move |_, _| {
            // Empties `woken`, whose bytes say only that requests arrived.
            let mut bytes = [0; 64];
            while matches!((&woken).read(&mut bytes), Ok(read) if read > 0) {}
            self.poll()
        });
        gtk::main();
    }

    /// Applies each request that the editors sent since the last call, and
    /// quits GTK's main loop once they have shut the socket.
    fn poll(&mut self) -> ControlFlow {
        loop {
            match self.requests.try_recv() {
                Ok(request) => self.apply(request),
                Err(TryRecvError::Empty) => return ControlFlow::Continue,
                Err(TryRecvError::Disconnected) => {
                    gtk::main_quit();
                    return ControlFlow::Break;
                }
            }
        }
    }

    fn apply(&mut self, request: Request<'_>) {
        match request {
            Request::Open(id, open) => {
                let answer = match self.open(id, open) {
                    Ok(page) => {
                        self.pages.insert(id, page);
                        FromHelper::Opened(id)
                    }
                    Err(reason) => FromHelper::Failed(id, reason),
                };
                self.to_editor.send(&answer);
            }
            Request::Script(id, script) => {
                if let Some(page) = self.pages.get(&id) {
                    page.evaluate(&script);
                }
            }
            Request::Place(id, place) => {
                if let Some(page) = self.pages.get(&id) {
                    page.place(place);
                }
            }
            Request::FocusHost(id) => {
                if let Some(page) = self.pages.get(&id) {
                    self.keyboard.give_to_host(&page.plug, page.window);
                }
            }
            Request::Menu(id, menu) => match self.pages.get(&id) {
                Some(page) => page.popup_menu(id, menu, self.to_editor.clone()),
                None => self
                    .to_editor
                    .send(&FromHelper::Chosen(id, menu.serial, None)),
            },
            Request::Close(id) => {
                if let Some(page) = self.pages.remove(&id) {
                    self.keyboard.forget(page.window);
                    page.close();
                }
                self.to_editor.send(&FromHelper::Closed(id));
            }
        }
    }

    /// Opens the page `id` in a plug inside the host's window that `open`
    /// names.
    ///
    /// # Errors
    ///
    /// Returns why the page didn't open.
    fn open(&mut self, id: PageId, open: Open) -> Result<OpenPage, String> {
        // gtk-rs takes an X11 window's id as an `i32`. A server's ids fit in
        // 29 bits.
        let socket = i32::try_from(open.window)
            .map_err(|_| format!("the host's window id {} is too large", open.window))?;
        let plug = plug_in(socket).ok_or("the host's window is gone")?;
        let Some(window) = u32::try_from(plug.id()).ok().and_then(NonZeroU32::new) else {
            plug.close();
            return Err("the plug has no X11 window".to_owned());
        };
        let to_editor = self.to_editor.clone();
        let x = Rc::clone(&self.x);
        let builder = wry_page::builder(
            &mut self.context,
            self.dev.clone(),
            self.assets,
            move |message| to_editor.send(&FromHelper::Message(id, message)),
            self.devtools,
        )
        // The page finishes loading long after the open returns, so the host
        // is usually back in its event loop when the first wake arrives. A
        // host that is still busy may queue that one too, so a second follows.
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, PageLoadEvent::Finished) {
                let host = socket.cast_unsigned();
                x.wake(host);
                let x = Rc::clone(&x);
                glib::timeout_add_local_once(SECOND_WAKE, move || x.wake(host));
            }
        });
        let webview = builder.build_gtk(&plug).map_err(|error| {
            plug.close();
            format!("the WebView did not start: {error}")
        })?;
        let click = take_keys_at_a_click(&plug, window, Rc::clone(&self.keyboard));
        let (right_click, last_right_click) = keep_right_clicks(&plug);
        let page = OpenPage {
            webview,
            plug,
            window,
            zoom: Cell::new(1.0),
            menu: gtk::Menu::new(),
            answer: RefCell::new(None),
            last_right_click,
            _click: click,
            _right_click: right_click,
        };
        // The page gets its size before it is shown, because GTK would show it
        // at 200 by 200 pixels.
        page.place(open.place);
        show(&page.plug);
        // The editor's open returns once the plug is in the host's window,
        // where the host may look for it at once.
        sync();
        Ok(page)
    }
}

/// A page, open in its host's window.
struct OpenPage {
    webview: WebView,
    plug: gtk::Plug,
    /// The plug's X11 window.
    window: NonZeroU32,
    /// The page's zoom, which turns its CSS pixels into GDK's units.
    zoom: Cell<f64>,
    /// The page's one menu, which each of its menus reuses, so the helper
    /// makes one menu for each page. GTK keeps it until the helper exits,
    /// because only `destroy` frees a menu, and gtk-rs marks it unsafe.
    menu: gtk::Menu,
    /// The handler that answers the editor about the menu that is up.
    answer: RefCell<Option<SignalHandlerId>>,
    /// The press of the last right-click on the page, which the next menu
    /// pops up for.
    last_right_click: Rc<RefCell<Option<gtk::gdk::Event>>>,
    /// Gives the page the keyboard at each click. GTK 3 doesn't keep a
    /// widget's gestures alive, so the page does.
    _click: gtk::GestureMultiPress,
    /// Keeps each right-click's press.
    _right_click: gtk::GestureMultiPress,
}

impl OpenPage {
    fn evaluate(&self, script: &str) {
        let _ = self.webview.evaluate_script(script);
    }

    /// Sizes the plug in GDK's units, and moves its window to the top left of
    /// the host's, because a host that isn't an XEmbed embedder never sizes
    /// it. GDK scales a window only by a whole number, so the page's zoom
    /// covers the rest of the host's scale, and the page lays out in the same
    /// CSS pixels as on Windows.
    fn place(&self, place: Place) {
        let zoom = place.scale / f64::from(self.plug.scale_factor());
        let units = |logical: u32| ((f64::from(logical) * zoom).round() as i32).max(1);
        let (width, height) = (units(place.width), units(place.height));
        // `resize` holds for one layout only. GTK uses a plug's default size at
        // every later one, and makes each side at least 200 pixels long when
        // the plug has none.
        self.plug.set_default_size(width, height);
        self.plug.resize(width, height);
        if let Some(window) = self.plug.window() {
            window.move_resize(0, 0, width, height);
        }
        let _ = self.webview.zoom(zoom);
        self.zoom.set(zoom);
    }

    /// Pops a GTK menu up with `menu`'s items, and sends the editor the
    /// item that the user chose, or none, once the menu closes. A menu that
    /// is still up closes first, without an answer, because the editor
    /// waits only for the newest.
    fn popup_menu(&self, id: PageId, menu: Menu, to_editor: ToEditor) {
        self.close_menu();
        let serial = menu.serial;
        let Some(window) = self.plug.window() else {
            to_editor.send(&FromHelper::Chosen(id, serial, None));
            return;
        };
        // Removed, the last menu's items are freed, their submenus with
        // them.
        for item in self.menu.children() {
            self.menu.remove(&item);
        }
        let chosen = Rc::new(RefCell::new(None));
        add_items(&self.menu, &menu.items, &chosen);
        // GTK emits it once the menu closes, after the chosen item's
        // `activate`.
        let done = self.menu.connect_selection_done(move |_| {
            to_editor.send(&FromHelper::Chosen(id, serial, chosen.take()));
        });
        self.menu.show_all();
        let zoom = self.zoom.get();
        let units = |pixels: f64| (pixels * zoom).round() as i32;
        let point = gtk::gdk::Rectangle::new(units(menu.x), units(menu.y), 1, 1);
        let click = self.last_right_click.take();
        self.menu.popup_at_rect(
            &window,
            &point,
            Gravity::NorthWest,
            Gravity::NorthWest,
            click.as_ref(),
        );
        *self.answer.borrow_mut() = Some(done);
    }

    /// Closes the menu that is up, if one is, without an answer.
    fn close_menu(&self) {
        if let Some(done) = self.answer.take() {
            self.menu.disconnect(done);
            self.menu.popdown();
        }
    }

    /// Takes the page out of the host's window before it returns, which
    /// [`Request::Close`] needs. The plug's window is unmapped at once, and
    /// GTK destroys the plug in an idle callback.
    fn close(self) {
        self.close_menu();
        let OpenPage { webview, plug, .. } = self;
        // Dropped, wry's WebView destroys its widget.
        drop(webview);
        plug.hide();
        plug.close();
        sync();
    }
}

/// Waits until the X server has carried out every request that GDK made.
fn sync() {
    if let Some(display) = gtk::gdk::Display::default() {
        display.sync();
    }
}

/// Returns a realized plug inside the X11 window `socket`, or `None` if that
/// window is gone, because GTK would then make the plug a window of its own on
/// the screen.
fn plug_in(socket: i32) -> Option<gtk::Plug> {
    let plug = gtk::Plug::new(socket);
    plug.realize();
    if plug
        .socket_window()
        .is_some_and(|window| is_on_server(&window))
    {
        Some(plug)
    } else {
        plug.close();
        None
    }
}

/// Shows the plug and maps its window. In XEmbed the embedder maps the
/// plug's window. A host without XEmbed never does, so the helper maps it.
fn show(plug: &gtk::Plug) {
    plug.show();
    if let Some(window) = plug.window() {
        window.show();
    }
}

/// Whether the X server still has `window`. GDK may keep a window's wrapper
/// after the server destroyed the window, so this calls `XGetGeometry` and
/// waits for the reply.
fn is_on_server(window: &gtk::gdk::Window) -> bool {
    gtk::gdk::error_trap_push();
    let _ = window.geometry();
    gtk::gdk::error_trap_pop() == 0
}

/// Returns a gesture that gives the page the keyboard whenever it is
/// clicked, and leaves the keyboard with the host until then. The gesture
/// runs in the capture phase, so it sees the press before the page takes it.
fn take_keys_at_a_click(
    plug: &gtk::Plug,
    window: NonZeroU32,
    keyboard: Rc<Keyboard>,
) -> gtk::GestureMultiPress {
    let click = gtk::GestureMultiPress::new(plug);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let pressed = plug.downgrade();
    click.connect_pressed(move |_, _, _, _| {
        if let Some(plug) = pressed.upgrade() {
            keyboard.give_to_page(&plug, window);
        }
    });
    select_keys(plug, false);
    click
}

/// Returns a gesture that keeps the press of each right-click on the plug,
/// and where it keeps it. GTK grabs the pointer for a menu with the click
/// that the menu pops up for. The gesture runs in the capture phase, so it
/// sees the press before the page takes it.
fn keep_right_clicks(
    plug: &gtk::Plug,
) -> (gtk::GestureMultiPress, Rc<RefCell<Option<gtk::gdk::Event>>>) {
    let gesture = gtk::GestureMultiPress::new(plug);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    gesture.set_button(gtk::gdk::BUTTON_SECONDARY);
    let last = Rc::new(RefCell::new(None));
    let kept = Rc::clone(&last);
    gesture.connect_pressed(move |gesture, _, _, _| {
        *kept.borrow_mut() = gesture.last_event(gesture.current_sequence().as_ref());
    });
    (gesture, last)
}

/// Adds `items` to `menu`. An item that the user activates puts its `id` in
/// `chosen`.
fn add_items(menu: &gtk::Menu, items: &[MenuItem], chosen: &Rc<RefCell<Option<String>>>) {
    for item in items {
        let entry: gtk::MenuItem = match item {
            MenuItem::Item {
                id,
                text,
                enabled,
                checked,
            } => {
                let entry = if *checked {
                    let check = gtk::CheckMenuItem::with_label(text);
                    check.set_active(true);
                    check.upcast()
                } else {
                    gtk::MenuItem::with_label(text)
                };
                entry.set_sensitive(*enabled);
                let (id, chosen) = (id.clone(), Rc::clone(chosen));
                entry.connect_activate(move |_| *chosen.borrow_mut() = Some(id.clone()));
                entry
            }
            MenuItem::Separator {} => gtk::SeparatorMenuItem::new().upcast(),
            MenuItem::Submenu { text, items } => {
                let entry = gtk::MenuItem::with_label(text);
                let submenu = gtk::Menu::new();
                add_items(&submenu, items, chosen);
                entry.set_submenu(Some(&submenu));
                entry
            }
        };
        menu.append(&entry);
    }
}

/// Selects key events on the plug's window, or stops selecting them. X sends
/// a key to the window under the pointer when that window is inside the
/// focused one, and passes it up through the window's parents to the first
/// that selects it, so a key over a plug that doesn't select keys reaches
/// the host's window.
fn select_keys(plug: &gtk::Plug, selected: bool) {
    if let Some(window) = plug.window() {
        let keys = EventMask::KEY_PRESS_MASK | EventMask::KEY_RELEASE_MASK;
        let events = window.events();
        window.set_events(if selected {
            events | keys
        } else {
            events - keys
        });
    }
}

/// XEmbed's messages from an embedder to its plug.
#[derive(Clone, Copy)]
#[repr(u32)]
enum XEmbed {
    WindowActivate = 1,
    WindowDeactivate = 2,
    FocusIn = 4,
    FocusOut = 5,
}

/// XEmbed's detail of a focus that stays on the widget that had it.
const XEMBED_FOCUS_CURRENT: u32 = 0;

/// How long after a page loads the helper wakes the host a second time
/// ([`XConnection::wake`]).
const SECOND_WAKE: Duration = Duration::from_millis(500);

/// The keyboard over the helper's pages: the page that holds it, from a
/// click until the hand-back. The helper tells each plug, as an XEmbed
/// embedder would, whether it is active and has the keyboard.
///
/// GTK counts a plug as active only when its embedder says so, and hosts
/// aren't XEmbed embedders, so the page would otherwise never have the focus,
/// and `document.hasFocus()` would stay false while the user types into it.
/// The page's transport hands the keyboard back only while it has the focus.
/// The helper never moves X's focus, which the host and the window manager
/// own.
struct Keyboard {
    x: Rc<XConnection>,
    holder: RefCell<Option<Holder>>,
}

/// The page that holds the keyboard.
struct Holder {
    window: NonZeroU32,
    plug: WeakRef<gtk::Plug>,
}

impl Keyboard {
    fn new(x: Rc<XConnection>) -> Keyboard {
        Keyboard {
            x,
            holder: RefCell::new(None),
        }
    }

    /// Gives the keyboard to the page in `plug`, whose X11 window is
    /// `window`, and takes it from the page that held it.
    fn give_to_page(&self, plug: &gtk::Plug, window: NonZeroU32) {
        let holder = Holder {
            window,
            plug: plug.downgrade(),
        };
        if let Some(previous) = self.holder.replace(Some(holder))
            && previous.window != window
            && let Some(previous_plug) = previous.plug.upgrade()
        {
            self.release(&previous_plug, previous.window);
        }
        select_keys(plug, true);
        self.x
            .xembed(window, [XEmbed::WindowActivate, XEmbed::FocusIn]);
    }

    /// Gives the keyboard back to the host from the page in `plug`, whose X11
    /// window is `window`.
    fn give_to_host(&self, plug: &gtk::Plug, window: NonZeroU32) {
        self.forget(window);
        self.release(plug, window);
    }

    /// Forgets the page in `window` as the page that holds the keyboard, as
    /// when the page closes.
    fn forget(&self, window: NonZeroU32) {
        let mut holder = self.holder.borrow_mut();
        if holder
            .as_ref()
            .is_some_and(|holder| holder.window == window)
        {
            *holder = None;
        }
    }

    fn release(&self, plug: &gtk::Plug, window: NonZeroU32) {
        plug.set_focus(None::<&gtk::Widget>);
        select_keys(plug, false);
        self.x
            .xembed(window, [XEmbed::FocusOut, XEmbed::WindowDeactivate]);
    }
}

/// The helper's own connection to the X server, apart from GDK's, through
/// which it sends messages to its plugs and to their hosts' windows.
struct XConnection {
    connection: RustConnection,
    xembed: xproto::Atom,
    wake: xproto::Atom,
}

impl XConnection {
    /// Connects to the X server that GDK uses.
    ///
    /// # Errors
    ///
    /// Returns why the connection failed.
    fn connect() -> Result<XConnection, String> {
        fn failed(error: impl Display) -> String {
            format!("the helper couldn't connect to the X server: {error}")
        }
        let (connection, _) = x11rb::connect(None).map_err(failed)?;
        let atom = |name: &[u8]| -> Result<xproto::Atom, String> {
            let cookie = connection.intern_atom(false, name).map_err(failed)?;
            Ok(cookie.reply().map_err(failed)?.atom)
        };
        let xembed = atom(b"_XEMBED")?;
        let wake = atom(b"_HAPTO_WAKE")?;
        Ok(XConnection {
            connection,
            xembed,
            wake,
        })
    }

    /// Sends the plug in `window` each of XEmbed's `messages`.
    fn xembed(&self, window: NonZeroU32, messages: [XEmbed; 2]) {
        let data = |message: XEmbed| {
            [
                x11rb::CURRENT_TIME,
                message as u32,
                XEMBED_FOCUS_CURRENT,
                0,
                0,
            ]
        };
        self.send(window.get(), self.xembed, &messages.map(data));
    }

    /// Sends the host's window `host` an empty client message, so that a JUCE
    /// host handles the events that the plug's arrival left in Xlib's queue.
    ///
    /// JUCE before 9.0.5 handles X events only when its X socket has data.
    /// When JUCE waits for a reply outside that handler, Xlib reads the events
    /// that came before the reply into its queue, where they stay until more
    /// data reaches the socket. So on an idle X server, the host doesn't learn
    /// of the plug, never maps its window, and shows a blank editor until the
    /// pointer moves. No host acts on this message's type.
    fn wake(&self, host: u32) {
        self.send(host, self.wake, &[[0; 5]]);
    }

    /// Sends `window` a client message of type `kind` for each of `messages`.
    /// The X server hands a message sent with no event mask to the client
    /// that made the window. An error, as for a window that is gone, is
    /// dropped, and so is every event that the connection gets.
    fn send(&self, window: u32, kind: xproto::Atom, messages: &[[u32; 5]]) {
        for &data in messages {
            let event = ClientMessageEvent::new(32, window, kind, data);
            let _ = self
                .connection
                .send_event(false, window, xproto::EventMask::NO_EVENT, event)
                .map(VoidCookie::ignore_error);
        }
        let _ = self.connection.flush();
        while let Ok(Some(_)) = self.connection.poll_for_event() {}
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use hapto_testkit::sync::PATIENCE;
    use rustix::fs::{CWD, FileType};

    use super::*;

    #[test]
    fn a_second_helper_on_a_locked_folder_keeps_its_data_apart_and_removes_it() {
        // The plugin's folder has a name that no helper scans for, because a
        // helper that another test starts meanwhile would take an unlocked
        // temporary folder for one left behind, and lock and remove it.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder =
            std::env::temp_dir().join(format!("hapto-test-data-{}-{now}", std::process::id()));
        std::fs::create_dir(&folder).expect("a folder for the test");
        let first = DataFolder::new(folder.clone()).expect("the first helper's folder");
        assert_eq!(first.path(), folder);
        let second = DataFolder::new(folder.clone()).expect("the second helper's folder");
        let apart = second.path().to_owned();
        assert_ne!(apart, folder, "the second helper's data is apart");
        assert!(apart.is_dir());
        drop(second);
        assert!(!apart.exists(), "its folder goes as it exits");
        drop(first);
        let again = DataFolder::new(folder.clone()).expect("a later helper's folder");
        assert_eq!(again.path(), folder, "the lock goes with the first helper");
        drop(again);
        std::fs::remove_dir_all(folder).expect("the test's folder goes");
    }

    #[test]
    fn a_temporary_folder_that_no_helper_holds_is_removed() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let left = base.join(temporary_name(1, 1, 0));
        let held = base.join(temporary_name(2, 2, 0));
        for folder in [&left, &held] {
            std::fs::create_dir_all(folder.join("storage")).expect("a folder");
        }
        // A helper that was killed leaves its lock's file, which no process
        // holds.
        File::create(left.join(LOCK)).expect("a lock's file");
        let _held = lock(&held).expect("a helper that still runs");
        remove_left_behind(&base);
        assert!(!left.exists(), "a folder that no helper holds goes");
        assert!(held.exists(), "a running helper's folder stays");
        drop(_held);
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn a_temporary_folder_without_a_lock_file_is_removed() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        // A removal that stopped partway leaves a folder without its lock's
        // file.
        let partway = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir_all(partway.join("storage")).expect("a folder");
        remove_left_behind(&base);
        assert!(!partway.exists(), "a folder without a lock file goes");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn checking_a_folder_without_a_lock_file_makes_no_lock_file() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let partway = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir_all(partway.join("storage")).expect("a folder");
        assert!(matches!(
            left_behind(&partway),
            Some(LeftBehind::NoLockFile)
        ));
        assert!(!partway.join(LOCK).exists(), "the check made no lock file");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn a_helper_removes_its_folder_while_another_checks_it() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let owned = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir(&owned).expect("a folder");
        let owner = lock(&owned).expect("the owner's lock");
        // The owner's `remove_dir_all` has deleted the folder's files, the
        // lock's among them, and is about to remove the folder, when another
        // helper checks the folder before removing it.
        std::fs::remove_file(owned.join(LOCK)).expect("the lock's file goes");
        let left = left_behind(&owned);
        std::fs::remove_dir(&owned).expect("the owner's removal finishes");
        drop((left, owner));
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn only_a_whole_temporary_name_counts() {
        assert!(is_temporary_name(&temporary_name(1, 2, 3)));
        assert!(is_temporary_name(&temporary_name(
            u32::MAX,
            u128::MAX,
            u64::MAX
        )));
        for name in [
            "hapto-webview-demo",
            "hapto-webview-1-2",
            "hapto-webview-1-2-3-4",
            "hapto-webview-1--3",
            "hapto-webview-1-2-x",
            ".hapto-webview-1-2-3",
        ] {
            assert!(!is_temporary_name(name), "{name} isn't a temporary name");
        }
    }

    #[test]
    fn a_plugin_s_folder_whose_name_starts_like_a_temporary_one_stays() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        // A plugin's data folder below the runtime folder, as when the user's
        // data folder is unknown, which its running helper locks in the
        // engine's folder.
        let engine = base.join(format!("{TEMPORARY}demo")).join("WebKitGTK");
        std::fs::create_dir_all(&engine).expect("the plugin's folder");
        let running = lock(&engine).expect("a running helper's lock");
        remove_left_behind(&base);
        assert!(engine.exists(), "the plugin's folder stays");
        drop(running);
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn a_lock_file_that_isn_t_a_regular_file_is_no_lock() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let fifo = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir(&fifo).expect("a folder");
        let mode = Mode::RUSR | Mode::WUSR;
        rustix::fs::mknodat(CWD, fifo.join(LOCK), FileType::Fifo, mode, 0).expect("a FIFO");
        let folder = base.join(temporary_name(2, 2, 0));
        std::fs::create_dir_all(folder.join(LOCK)).expect("a folder");
        let (checked, check) = mpsc::channel();
        let checking = std::thread::spawn({
            let (fifo, folder, base) = (fifo.clone(), folder.clone(), base.clone());
            move || {
                let no_locks = [&fifo, &folder].map(|checked| left_behind(checked).is_none());
                remove_left_behind(&base);
                let _ = checked.send(());
                no_locks
            }
        });
        let returned = check.recv_timeout(PATIENCE).is_ok();
        // Opened for reading and writing, the FIFO lets every open of it
        // return, whichever way it opens, so the thread can be joined.
        let _release =
            (!returned).then(|| File::options().read(true).write(true).open(fifo.join(LOCK)));
        let no_locks = checking.join().expect("the checking thread");
        assert!(returned, "the checks don't wait on the FIFO");
        assert_eq!(no_locks, [true, true], "a FIFO and a folder are no locks");
        assert!(fifo.exists() && folder.exists(), "both folders stay");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn a_lock_file_that_is_a_symlink_is_no_lock() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        // A file that no process locks, which the symlink leads to.
        let elsewhere = base.join("elsewhere");
        File::create(&elsewhere).expect("a file");
        let folder = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir(&folder).expect("a folder");
        symlink(&elsewhere, folder.join(LOCK)).expect("a symlink");
        assert!(left_behind(&folder).is_none(), "a symlink is no lock");
        remove_left_behind(&base);
        assert!(folder.exists(), "the folder stays");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn a_symlink_with_a_temporary_folder_s_name_stays() {
        let (base, _test) = temporary_folder().expect("a folder for the test");
        // A folder that no helper holds, which the symlink leads to.
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("a folder");
        File::create(elsewhere.join(LOCK)).expect("a lock's file");
        let link = base.join(temporary_name(1, 1, 0));
        symlink(&elsewhere, &link).expect("a symlink");
        remove_left_behind(&base);
        assert!(link.symlink_metadata().is_ok(), "the symlink stays");
        assert!(elsewhere.join(LOCK).exists(), "its folder stays");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    #[test]
    fn helpers_remove_their_folders_while_another_removes_those_left_behind() {
        const CYCLES: u64 = 1000;
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let done = AtomicBool::new(false);
        let failures: Vec<io::Error> = std::thread::scope(|scope| {
            // Four threads check at once, because with one or two, a check
            // that made the lock's file met a removal too rarely on ext4.
            for _ in 0..4 {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        remove_left_behind(&base);
                    }
                });
            }
            // Nothing here panics, so `done` is set and the scope ends.
            let failures = (0..CYCLES)
                .filter_map(|cycle| make_and_remove(&base, cycle).err())
                .collect();
            done.store(true, Ordering::Relaxed);
            failures
        });
        assert!(
            failures.is_empty(),
            "{} of {CYCLES} removals failed, the first with {:?}",
            failures.len(),
            failures.first()
        );
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }

    /// Makes a temporary folder in `base` as a helper does, with some data,
    /// and removes it as the helper does as it exits.
    fn make_and_remove(base: &Path, cycle: u64) -> io::Result<()> {
        let name = temporary_name(std::process::id(), 0, cycle);
        let making = base.join(format!(".{name}"));
        std::fs::create_dir(&making)?;
        let owner = lock(&making).map_err(io::Error::other)?;
        // More files make the removal longer, so a check meets it more often.
        for file in 0..8 {
            std::fs::write(making.join(format!("data-{file}")), b"data")?;
        }
        std::fs::create_dir_all(making.join("storage/deeper"))?;
        std::fs::write(making.join("storage/deeper/data"), b"data")?;
        let folder = base.join(name);
        std::fs::rename(&making, &folder)?;
        let removed = std::fs::remove_dir_all(&folder);
        drop(owner);
        removed
    }

    #[test]
    fn a_folder_whose_lock_file_can_t_be_opened_stays() {
        // The superuser can open any file.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let (base, _test) = temporary_folder().expect("a folder for the test");
        let shut = base.join(temporary_name(1, 1, 0));
        std::fs::create_dir(&shut).expect("a folder");
        File::create(shut.join(LOCK)).expect("a lock's file");
        let set_mode = |mode| std::fs::set_permissions(&shut, Permissions::from_mode(mode));
        set_mode(0o000).expect("a folder that this user can't open");
        let no_lock = left_behind(&shut).is_none();
        remove_left_behind(&base);
        set_mode(0o700).expect("a folder that this user can open");
        assert!(no_lock, "a lock file that can't be opened is no lock");
        assert!(shut.join(LOCK).exists(), "the folder stays");
        std::fs::remove_dir_all(base).expect("the test's folder goes");
    }
}
