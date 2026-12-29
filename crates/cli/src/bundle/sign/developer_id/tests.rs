//! A macOS release is signed with the one Developer ID that the manifest
//! names, its resources' programs before the bundle, and notarized in one
//! submission whose answer decides whether the bundles replace the earlier
//! ones. Shell scripts stand in for Apple's programs, and note how each was
//! called.

use super::certificate;

/// What `security find-identity -v -p codesigning` prints.
const LISTED: &str = r#"  1) AAAA000000000000000000000000000000000001 "Apple Development: Ann Example (AAAAAAAAAA)"
  2) BBBB000000000000000000000000000000000002 "Developer ID Application: Example (ABCDE12345)"
  3) CCCC000000000000000000000000000000000003 "Developer ID Application: Other-Name (ZZZZZ12345)"
  4) DDDD000000000000000000000000000000000004 "Developer ID Application: Other-Name (ZZZZZ12345)"
  2) BBBB000000000000000000000000000000000002 "Developer ID Application: Example (ABCDE12345)"
  6) EEEE000000000000000000000000000000000005 "Developer ID Application: Example (ABCDE12345)" (CSSMERR_TP_CERT_REVOKED)
  7) FFFF000000000000000000000000000000000006 "Developer ID Application: The "Quoted" Company (QQQQQ12345)"
     7 valid identities found
"#;

#[test]
fn the_identity_names_one_developer_id() {
    let example = "BBBB000000000000000000000000000000000002";
    for identity in [
        "Developer ID Application: Example (ABCDE12345)",
        "ABCDE12345",
        "Example",
        "bbbb000000000000000000000000000000000002",
    ] {
        assert_eq!(
            certificate(LISTED, identity).expect("one"),
            example,
            "{identity}"
        );
    }
    let quoted = "FFFF000000000000000000000000000000000006";
    assert_eq!(certificate(LISTED, "QQQQQ12345").expect("one"), quoted);
    for (identity, words) in [
        ("Nobody", "Developer ID Application: Example (ABCDE12345)"),
        ("Ann Example", "the kind that Apple notarizes"),
        ("ZZZZZ12345", "DDDD000000000000000000000000000000000004"),
        (
            "EEEE000000000000000000000000000000000005",
            "CSSMERR_TP_CERT_REVOKED",
        ),
        ("-", "ad hoc"),
    ] {
        let refused = certificate(LISTED, identity).expect_err("not one");
        assert!(
            format!("{refused:#}").contains(words),
            "{words} in: {refused:#}"
        );
    }
    let refused = certificate("     0 valid identities found\n", "Example").expect_err("none");
    assert!(format!("{refused:#}").ends_with("are none"), "{refused:#}");
}

#[cfg(unix)]
mod scripted {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::super::super::settings::{Settings, Variables};
    use super::super::{DeveloperId, Tools};
    use super::LISTED;
    use crate::bundle::component::Component;
    use crate::bundle::layout::{COMPONENT, MACH_O};
    use crate::bundle::{Arch, Bundles, ComponentBundle, Format, Resources, Signer, Site};
    use crate::tests::temp;

    /// The start of a library for one processor, and of a universal one.
    const THIN: [u8; 8] = [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1];
    const UNIVERSAL: [u8; 8] = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, bytes).expect("written");
    }

    /// The hash of the certificate that the manifest names.
    const HASH: &str = "BBBB000000000000000000000000000000000002";

    /// Notes the call in `calls`, and fails when `fail` names the program or
    /// its subcommand. With a file `once` it does so in that call alone.
    const NOTE: &str = r#"
here=$(dirname "$0")
echo "$(basename "$0") $*" >> "$here/calls"
for word in "$(basename "$0")" "$2"; do
  if grep -qsx -- "$word" "$here/fail"; then
    if [ -e "$here/once" ]; then rm "$here/once" "$here/fail"; fi
    echo "$word says no" >&2
    exit 65
  fi
done
"#;

    /// Returns a folder of scripts for the programs, where the notary service
    /// answers with `status`.
    fn scripts(name: &str, status: &str) -> PathBuf {
        let dir = temp(name);
        let script = |name: &str, more: &str| {
            write(&dir.join(name), format!("{NOTE}{more}\n").as_bytes());
        };
        script("codesign", "");
        script("ditto", "");
        // A test writes the program's name alone into an `Info.plist`.
        script("plutil", "cat \"$4\"");
        script("security", "cat \"$here/listed\"");
        script("xcrun", "cat \"$here/$2\" 2>/dev/null || true");
        write(&dir.join("listed"), LISTED.as_bytes());
        let answer = json!({ "id": "1-2-3", "status": status, "message": "done" });
        write(&dir.join("submit"), answer.to_string().as_bytes());
        let log = json!({ "issues": [{ "path": "Gain.vst3/x", "message": "not signed" }] });
        write(&dir.join("log"), log.to_string().as_bytes());
        dir
    }

    fn signer(scripts: &Path) -> anyhow::Result<DeveloperId> {
        let macos = json!({ "identity": "ABCDE12345", "notary-profile": "example" });
        let settings = Settings::read(&json!({ "macos": macos })).expect("settings");
        DeveloperId::new(
            &settings.macos.expect("the table"),
            scripts,
            &mut Variables::new(&|_| None),
            Tools {
                scripts: Some(scripts.to_path_buf()),
            },
        )
    }

    fn calls(scripts: &Path) -> Vec<String> {
        let log = std::fs::read_to_string(scripts.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_file(scripts.join("calls"));
        log.lines().map(str::to_owned).collect()
    }

    /// `codesign` signs a whole bundle with its main program, so what is
    /// beside that program is signed first, whatever it is called.
    #[test]
    fn the_code_among_the_resources_is_found_and_a_main_program_comes_last() {
        let dir = scripts("code-in-resources", "Accepted");
        let bundle = dir.join("Gain.vst3");
        let resources = bundle.join("Contents/Resources");
        write(&bundle.join("Contents/MacOS/Gain"), &UNIVERSAL);
        write(&resources.join("Helper.app/Contents/Info.plist"), b"Helper");
        for (file, start) in [
            ("Helper.app/Contents/MacOS/Helper", THIN),
            ("Helper.app/Contents/MacOS/worker", THIN),
            ("Helper.app/Contents/Frameworks/lib.dylib", THIN),
            ("lib.dylib", UNIVERSAL),
            // A Java class starts as a universal library does.
            ("A.class", [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 65]),
        ] {
            write(&resources.join(file), &start);
        }
        write(&resources.join("short"), &[0xca, 0xfe, 0xba, 0xbe]);
        write(&resources.join("room.wav"), b"RIFF");
        let signer = signer(&dir).expect("a signer");
        let found = signer.code_in_resources(&bundle).expect("read");
        let _ = std::fs::remove_dir_all(&dir);
        let expected = [
            "Helper.app/Contents/Frameworks/lib.dylib",
            "Helper.app/Contents/MacOS/worker",
            "lib.dylib",
            "Helper.app/Contents/MacOS/Helper",
        ];
        assert_eq!(found, expected.map(|file| resources.join(file)));
    }

    #[test]
    fn a_wrong_sign_in_shows_before_the_build() {
        let dir = scripts("notary-sign-in", "Accepted");
        write(&dir.join("fail"), b"history\n");
        let refused = format!("{:#}", signer(&dir).expect_err("no sign-in"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(refused.contains("couldn't sign in"), "{refused}");
        assert!(refused.contains("history says no"), "{refused}");
    }

    #[test]
    fn the_resources_code_is_signed_before_the_bundle() {
        let dir = scripts("developer-id-sign", "Accepted");
        let bundle = dir.join("Gain.vst3");
        write(&bundle.join("Contents/Resources/lib.dylib"), &THIN);
        let signer = signer(&dir).expect("a signer");
        calls(&dir);
        signer.sign(&bundle).expect("signed");
        let signed = calls(&dir);
        write(&dir.join("fail"), b"codesign\n");
        let failed = signer.sign(&bundle);
        let _ = std::fs::remove_dir_all(&dir);
        let flags = "codesign --force --options runtime --timestamp";
        let bundle = bundle.display();
        assert_eq!(
            signed,
            [
                format!(
                    "{flags} --preserve-metadata=entitlements --sign {HASH} \
                     {bundle}/Contents/Resources/lib.dylib"
                ),
                format!("{flags} --sign {HASH} {bundle}"),
            ]
        );
        assert!(failed.is_err(), "codesign's failure is the command's");
    }

    #[test]
    fn one_submission_notarizes_every_bundle_and_each_gets_the_ticket() {
        let dir = scripts("notarize", "Accepted");
        let signer = signer(&dir).expect("a signer");
        let sign_in = calls(&dir);
        let folder = dir.join("notarize");
        let bundles = [dir.join("Gain.vst3"), dir.join("Gain.component")];
        signer.notarize(&bundles, &folder).expect("accepted");
        signer.staple(&bundles).expect("stapled");
        let calls = calls(&dir);
        let left = folder.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            sign_in,
            [
                "security find-identity -v -p codesigning",
                "xcrun notarytool history --keychain-profile example",
            ]
        );
        let (dir, upload) = (dir.display(), folder.display());
        assert_eq!(
            calls,
            [
                format!("ditto {dir}/Gain.vst3 {upload}/upload/Gain.vst3"),
                format!("ditto {dir}/Gain.component {upload}/upload/Gain.component"),
                format!("ditto -c -k {upload}/upload {upload}/upload.zip"),
                format!(
                    "xcrun notarytool submit {upload}/upload.zip --wait --output-format json \
                     --keychain-profile example"
                ),
                format!("xcrun stapler staple {dir}/Gain.vst3"),
                format!("xcrun stapler staple {dir}/Gain.component"),
            ]
        );
        assert!(!left, "the archive is removed");
    }

    /// `notarytool` ends with success for software that the service refused.
    #[test]
    fn a_refusal_lists_what_the_service_found() {
        let dir = scripts("notarize-refused", "Invalid");
        let signer = signer(&dir).expect("a signer");
        let bundles = [dir.join("Gain.vst3")];
        let refusal = || {
            let refused = signer.notarize(&bundles, &dir.join("notarize"));
            format!("{:#}", refused.expect_err("refused"))
        };
        let refused = refusal();
        write(&dir.join("log"), b"no log");
        let unread = refusal();
        write(&dir.join("submit"), b"");
        write(&dir.join("fail"), b"submit\n");
        let unanswered = refusal();
        let _ = std::fs::remove_dir_all(&dir);
        for words in [
            "Invalid for the submission 1-2-3",
            "Gain.vst3/x: not signed",
        ] {
            assert!(refused.contains(words), "{words} in: {refused}");
        }
        assert!(unread.contains("notarytool log 1-2-3"), "{unread}");
        assert!(unanswered.contains("submit says no"), "{unanswered}");
    }

    #[test]
    fn a_ticket_that_is_late_is_asked_for_again_and_a_missing_one_is_named() {
        let dir = scripts("staple", "Accepted");
        let signer = signer(&dir).expect("a signer");
        let bundles = [dir.join("Gain.vst3"), dir.join("Gain.component")];
        write(&dir.join("once"), b"");
        write(&dir.join("fail"), b"staple\n");
        calls(&dir);
        let late = signer.staple(&bundles);
        let asked = calls(&dir).len();
        write(&dir.join("fail"), b"staple\n");
        let missing = signer.staple(&bundles).expect_err("no ticket");
        let _ = std::fs::remove_dir_all(&dir);
        late.expect("stapled at the second try");
        assert_eq!(asked, 3, "twice for the first bundle");
        let missing = format!("{missing:#}");
        for name in ["Gain.vst3", "Gain.component"] {
            let finish = format!("xcrun stapler staple '{}'", dir.join(name).display());
            assert!(missing.contains(&finish), "{finish} in: {missing}");
        }
    }

    /// Lays out both bundles and the app at `site`, with `module` as the
    /// program of each, and has them notarized.
    fn release(site: &Site, module: &Path) -> anyhow::Result<()> {
        let lay_out = |layout| site.lay_out(layout, module, Arch::Aarch64, |_, _| Ok(()));
        let record = b"hapto-au 1\0aufx\0Gain\0Hapt\0Hapto\0Gain\0Effect\0";
        let bundles = Bundles {
            vst3: Some(lay_out(&MACH_O)?),
            component: Some(ComponentBundle {
                bundle: lay_out(&COMPONENT)?,
                component: Component::parse(record)?,
            }),
            stale: None,
        };
        let app = site.lay_out_app(Format::MachO, module, |_, _| Ok(()))?;
        site.notarize(&bundles, Some(app))
    }

    #[test]
    fn a_release_replaces_the_earlier_one_only_once_apple_accepts_it() {
        let dir = scripts("release", "Invalid");
        let module = dir.join("built");
        let site = Site {
            root: dir.join("bundle"),
            staging: dir.join("hapto/staging"),
            file: "Gain".to_owned(),
            resources: Resources::default(),
            signer: Signer::DeveloperId(signer(&dir).expect("a signer")),
        };
        let names = ["Gain.vst3", "Gain.component", "Gain.app"];
        let modules = || {
            names.map(|name| {
                let module = site.root.join(name).join("Contents/MacOS/Gain");
                std::fs::read_to_string(module).unwrap_or_default()
            })
        };
        for name in names {
            write(&site.root.join(name).join("Contents/MacOS/Gain"), b"old");
        }
        write(&module, b"new");
        let refused = release(&site, &module);
        let after_refusal = modules();
        calls(&dir);
        write(&dir.join("submit"), br#"{"id":"1","status":"Accepted"}"#);
        let accepted = release(&site, &module);
        let after = modules();
        let calls = calls(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(refused.is_err(), "Apple refused the bundles");
        assert_eq!(after_refusal, ["old", "old", "old"]);
        accepted.expect("released");
        assert_eq!(after, ["new", "new", "new"]);
        let of = |start: &str| -> Vec<&str> {
            calls
                .iter()
                .filter(|call| call.starts_with(start))
                .filter_map(|call| call.rsplit('/').next())
                .collect()
        };
        assert_eq!(of("codesign"), names, "each is signed");
        assert_eq!(of("ditto")[..3], names, "each is in the archive");
        assert_eq!(of("xcrun stapler"), names, "each gets the ticket");
    }
}
