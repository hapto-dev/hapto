//! The plugin's own module, the library that the host loaded the plugin from.
//!
//! A VST3 module on Linux stays loaded from the host's first call into it
//! until the process ends, and one on Windows once any editor has opened or a
//! timer has leaked. On Windows and Linux, a VST3 module or a build for the C
//! interface, such as the JUCE adapter's, is pinned once the async runtime
//! starts, because the runtime's threads run its code until the process ends.
//! Without the pin, Windows unloads such a build under those threads. glibc
//! keeps a library loaded while a live thread has a `thread_local!` value's
//! destructor in it, as each of the runtime's threads does, so on Linux the
//! pin guards a C library, or a version of one, that doesn't. glibc doesn't
//! keep it loaded for the destructor behind std's handle to a thread. A test
//! binary or an app is never unloaded, so neither needs the pin. A macOS
//! module needs none either, because dyld never unloads an image that has
//! thread-local variables, and Rust's standard library gives every module
//! some.

#[cfg(all(windows, any(feature = "vst3", feature = "cabi"), not(miri)))]
use windows_sys::Win32::Foundation::HINSTANCE;

/// Returns this module's handle. Window classes belong to the module that
/// registers them, so two plugins in one host each register their own.
#[cfg(all(windows, feature = "vst3", not(miri)))]
pub(crate) fn handle() -> HINSTANCE {
    use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;

    find(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT)
}

/// Keeps this module loaded until the process ends, from any thread. The
/// first call pins it, and every later call changes nothing.
///
/// The pin is for what the module may have left with the host, such as a
/// detached timer's window or handler, or a window class, subclass or hook
/// that an editor's toolkit made. A host may unload the module once its last
/// instance is gone and load it again at another address, and the host or
/// the system would then call code that is no longer mapped. A pinned module
/// keeps its mapping, so the host's next load gets the same one, and the
/// module's entry point (`InitDll` or `ModuleEntry`) runs again with every
/// static as it was left. No static in Hapto assumes a fresh mapping, and the
/// timer's window class is unregistered at `ExitDll` and registered again by
/// the next timer.
///
/// The cost is that the module's file stays in use until the host exits. The
/// pin can't be tested in-process, because a test binary is never unloaded.
pub(crate) fn keep_loaded() {
    #[cfg(all(
        any(windows, target_os = "linux"),
        any(feature = "vst3", feature = "cabi"),
        not(miri)
    ))]
    {
        static PINNED: std::sync::Once = std::sync::Once::new();
        PINNED.call_once(pin);
    }
}

/// Keeps the module loaded on Linux, as [`keep_loaded`] does. The VST3 entry
/// points call it, so the module stays loaded from the host's first call.
///
/// The first time a thread asks Rust's standard library for its own handle
/// (`std::thread::current`), the library registers a destructor for it with
/// the C library, which calls it when the thread ends. Hapto asks on the
/// host's threads, to check which thread a call runs on, and the library does
/// too when one of its channels blocks. A host may unload the module before
/// such a thread ends, as JUCE's hosts do after a scan, and the destructor then
/// runs code that is no longer mapped. Windows runs a module's thread
/// destructors through the module itself, and stops when it is unloaded.
#[cfg(feature = "vst3")]
pub(crate) fn on_entry() {
    if cfg!(target_os = "linux") {
        keep_loaded();
    }
}

/// Pins the module with the loader's own flag.
#[cfg(all(windows, any(feature = "vst3", feature = "cabi"), not(miri)))]
fn pin() {
    use windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_PIN;

    // The result goes unchecked, because the address is one of the running
    // module's own functions, which the loader always finds.
    find(GET_MODULE_HANDLE_EX_FLAG_PIN);
}

/// Pins the module by calling `dlopen` on its own file with
/// `RTLD_NOLOAD | RTLD_NODELETE`, which marks the module so that it is never
/// unloaded. In an executable, which is never unloaded, and in a module
/// loaded some other way, as with `dlmopen`, the call finds nothing and the
/// module stays as it is.
#[cfg(all(
    target_os = "linux",
    any(feature = "vst3", feature = "cabi"),
    not(miri)
))]
fn pin() {
    use std::ffi::c_void;
    use std::mem::MaybeUninit;

    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: the address is one of this module's own functions, and `info`
    // is valid for writing one `Dl_info`.
    let found = unsafe { libc::dladdr(pin as *const c_void, info.as_mut_ptr()) };
    if found == 0 {
        return;
    }
    // SAFETY: `dladdr` filled `info`, because it returned non-zero.
    let file = unsafe { info.assume_init() }.dli_fname;
    if file.is_null() {
        return;
    }
    // SAFETY: `file` is the module's file name, which the loader keeps while
    // the module is loaded, as it is. With `RTLD_NOLOAD`, `dlopen` loads
    // nothing, so no initializer runs. It adds a reference that is never
    // closed.
    unsafe {
        libc::dlopen(
            file,
            libc::RTLD_LAZY | libc::RTLD_NOLOAD | libc::RTLD_NODELETE,
        )
    };
}

/// Returns the path of the file that this module was loaded from, which is
/// the plugin's module in a host and the program in an app or a test.
#[cfg(all(windows, hapto_hosted, not(miri)))]
pub(crate) fn file() -> std::io::Result<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::PathBuf;

    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    };

    let module = find(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT);
    if module.is_null() {
        // A null handle would name the program, which in a host is the host.
        return Err(io::Error::other("the loader found no module for this code"));
    }
    // The loader cuts a path that doesn't fit the buffer with its null and
    // returns the buffer's length, so the buffer doubles until the path
    // fits. A path has at most 32,767 characters.
    let mut path = vec![0_u16; 260];
    loop {
        let room = u32::try_from(path.len()).unwrap_or(u32::MAX);
        // SAFETY: `module` is this module's handle, and `path` is valid for
        // writing `room` characters.
        let written = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), room) } as usize;
        if written == 0 {
            return Err(io::Error::last_os_error());
        }
        if let Some(name) = path.get(..written).filter(|name| name.len() < path.len()) {
            return Ok(PathBuf::from(OsString::from_wide(name)));
        }
        path.resize(path.len() * 2, 0);
    }
}

/// Returns the path of the file that this module was loaded from, which is
/// the plugin's module in a host and the program in an app or a test.
#[cfg(all(target_os = "linux", hapto_hosted, not(miri)))]
pub(crate) fn file() -> std::io::Result<std::path::PathBuf> {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::PathBuf;

    // The loader's own name for a module, which `dladdr` returns, can be
    // relative to a working directory that has changed since, or a name with
    // no folder, which is the program's or a library's. The kernel lists the
    // file behind every mapping by its full path.
    let maps = std::fs::read("/proc/self/maps")
        .map_err(|error| io::Error::new(error.kind(), format!("/proc/self/maps: {error}")))?;
    mapped_file(&maps, file as *const () as usize)
        .map(|path| PathBuf::from(OsStr::from_bytes(path)))
        .ok_or_else(|| io::Error::other("the system names no file for this code"))
}

/// Returns the path of the file that is mapped at `address`, from the text
/// of `/proc/self/maps`, or `None` where the memory there maps no file.
///
/// A path that holds a line break comes back as the kernel wrote it, with
/// `\012` for the break.
#[cfg(all(target_os = "linux", hapto_hosted, not(miri)))]
fn mapped_file(maps: &[u8], address: usize) -> Option<&[u8]> {
    maps.split(|&byte| byte == b'\n').find_map(|line| {
        // A line is `start-end perms offset device inode path`. The path is
        // padded on its left. Memory that maps no file has none, or a name
        // in brackets, which has no leading slash.
        let mut fields = line.splitn(6, |&byte| byte == b' ');
        let range = std::str::from_utf8(fields.next()?).ok()?;
        let (start, end) = range.split_once('-')?;
        let start = usize::from_str_radix(start, 16).ok()?;
        let end = usize::from_str_radix(end, 16).ok()?;
        if !(start..end).contains(&address) {
            return None;
        }
        let path = fields.nth(4)?.trim_ascii_start();
        // The kernel marks a file that was removed or replaced after it was
        // mapped, which is still where the module was loaded from.
        let path = path.strip_suffix(b" (deleted)").unwrap_or(path);
        path.starts_with(b"/").then_some(path)
    })
}

/// Returns the path of the file that this module was loaded from, which is
/// the plugin's module in a host and the program in an app or a test.
#[cfg(all(unix, not(target_os = "linux"), hapto_hosted, not(miri)))]
pub(crate) fn file() -> std::io::Result<std::path::PathBuf> {
    use std::ffi::{CStr, OsStr, c_void};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::PathBuf;

    let unnamed = || io::Error::other("the loader names no file for this code");
    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: the address is one of this module's own functions, and `info`
    // is valid for writing one `Dl_info`.
    let found = unsafe { libc::dladdr(file as *const c_void, info.as_mut_ptr()) };
    if found == 0 {
        return Err(unnamed());
    }
    // SAFETY: `dladdr` filled `info`, because it returned non-zero.
    let name = unsafe { info.assume_init() }.dli_fname;
    if name.is_null() {
        return Err(unnamed());
    }
    // SAFETY: `name` is the module's file name, a C string that the loader
    // keeps while the module is loaded, as it is.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    // dyld and Android's linker name every module in full.
    Ok(PathBuf::from(OsStr::from_bytes(name)))
}

/// Returns this module's handle, found from the address of one of its own
/// functions, with `flags` added.
#[cfg(all(windows, any(feature = "vst3", feature = "cabi"), not(miri)))]
fn find(flags: u32) -> HINSTANCE {
    use std::ffi::c_void;

    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleHandleExW,
    };

    let mut module: HINSTANCE = std::ptr::null_mut();
    // SAFETY: the address is this module's own function, `flags` either adds
    // no reference or pins the module, and `module` has room for the handle.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | flags,
            find as *const c_void as *const u16,
            &mut module,
        )
    };
    module
}

#[cfg(all(test, target_os = "linux", hapto_hosted, not(miri)))]
mod tests;
