//! `export_au!`, which is defined wherever the `au` feature is on, so that
//! it refuses every system but macOS with a message of its own.

/// Exports a [`Plugin`](crate::Plugin) as an Audio Unit (AUv2), with the
/// factory that the component bundle's `Info.plist` names,
/// `HaptoAudioUnitFactory`.
///
/// Use it once, at the root of a `cdylib` crate, as `export_vst3!` is used. A
/// binary links only one plugin's exports, because two would define the same
/// symbol.
///
/// It refuses to build for:
///
/// - A crate built with `panic = "abort"`, under which a panic ends the host.
/// - Any system but macOS, the only one that loads Audio Units.
/// - An effect with no layout that has inputs, because Logic and `auval`
///   refuse an effect without an input bus.
///
/// # Examples
///
/// ```no_run
#[doc = include_str!("../doc/gain.rs")]
/// # #[cfg(target_os = "macos")]
/// hapto_host::export_au!(Gain);
/// ```
#[macro_export]
#[cfg_attr(docsrs, doc(cfg(feature = "au")))]
macro_rules! export_au {
    ($plugin:ty) => {
        const _: &[$crate::layout::Width] = $crate::widths::<$plugin>();

        #[cfg(not(panic = "unwind"))]
        ::std::compile_error!(
            "an Audio Unit needs panic = \"unwind\", because with abort a panic ends the host"
        );

        #[cfg(not(target_os = "macos"))]
        ::std::compile_error!("the Audio Units exporter builds only for macOS");

        #[cfg(target_os = "macos")]
        const _: () = $crate::au::check::<$plugin>();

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
