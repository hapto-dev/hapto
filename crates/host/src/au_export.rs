//! `export_au!`, which is defined wherever the `au` feature is on, and
//! exports the plugin on macOS alone, so that a plugin crate writes the same
//! line for every system.

/// Exports a [`Plugin`](crate::Plugin) as an Audio Unit (AUv2), with the
/// factory that the component bundle's `Info.plist` names,
/// `HaptoAudioUnitFactory`.
///
/// Use it once, at the root of a `cdylib` crate, as `export_vst3!` is used. A
/// binary links only one plugin's exports, because two would define the same
/// symbol. On macOS it also puts a record of the component in the binary,
/// from which `cargo hapto build` writes the bundle's `AudioComponents`
/// entry. On any other system it exports nothing, so a crate that builds
/// everywhere needs no `cfg` on the system for this line.
///
/// On every system it refuses to build for a plugin whose
/// [`midi_groups`](crate::PluginInfo::midi_groups),
/// [`note_controllers`](crate::PluginInfo::note_controllers) or
/// [`registered_controllers`](crate::PluginInfo::registered_controllers)
/// break the rules that their fields give for the build. On macOS it also
/// refuses to build for:
///
/// - A crate built with `panic = "abort"`, under which a panic ends the host.
/// - An effect with no layout that has inputs, because Logic and `auval`
///   refuse an effect without an input bus.
///
/// # Examples
///
/// ```no_run,standalone_crate
#[doc = include_str!("../doc/gain.rs")]
/// hapto_host::export_au!(Gain);
/// ```
#[macro_export]
#[cfg_attr(docsrs, doc(cfg(feature = "au")))]
macro_rules! export_au {
    ($plugin:ty) => {
        const _: &[$crate::layout::Width] = $crate::widths::<$plugin>();
        const _: () = $crate::check_info::<$plugin>();

        #[cfg(all(target_os = "macos", not(panic = "unwind")))]
        ::std::compile_error!(
            "an Audio Unit needs panic = \"unwind\", because with abort a panic ends the host"
        );

        #[cfg(target_os = "macos")]
        const _: () = {
            $crate::au::check::<$plugin>();

            const LEN: usize = $crate::au::record_len::<$plugin>();
            /// The component's record, which `cargo hapto build` reads
            /// from this section.
            #[used]
            #[allow(unsafe_code, reason = "a section that cargo hapto finds by name")]
            #[unsafe(link_section = "__DATA,__hapto_au")]
            static RECORD: [u8; LEN] = $crate::au::record::<$plugin, LEN>();
        };

        /// The component's factory, which AudioToolbox calls for each
        /// instance.
        #[cfg(target_os = "macos")]
        #[allow(unsafe_code, reason = "a component entry point the host finds by name")]
        #[unsafe(no_mangle)]
        pub extern "C" fn HaptoAudioUnitFactory(
            _description: *const ::std::ffi::c_void,
        ) -> *mut ::std::ffi::c_void {
            $crate::au::factory::<$plugin>()
        }
    };
}
