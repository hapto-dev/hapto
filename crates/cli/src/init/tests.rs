//! `cargo hapto init` makes a plugin's identity from its folder's name and
//! its flags, writes fresh ids, writes each kind with its page or without
//! it, fills every placeholder of the template, and writes only into a new
//! or empty folder.

use std::path::{Path, PathBuf};

use clap::ValueEnum as _;

use super::{
    COMMON, CRATES, Identity, Kind, NewCrate, Options, TAKEN, Template, au_code, cd_line, class_id,
    crate_name, folder_name, sections, write,
};
use crate::tests::temp;

/// What `init` writes with no flags: an effect, with its page.
const DEFAULT: Template = Template {
    kind: Kind::Effect,
    page: true,
};

fn identity(folder: &str) -> Identity {
    Identity::new(folder, DEFAULT, None, None, None, [7; 16]).expect("an identity")
}

/// Every template that `init` writes: each kind, with its page and without.
fn templates() -> Vec<Template> {
    Kind::value_variants()
        .iter()
        .flat_map(|&kind| [true, false].map(|page| Template { kind, page }))
        .collect()
}

/// Every file of every template, each once.
fn every_file() -> Vec<(&'static str, &'static str)> {
    let mut files: Vec<(&str, &str)> = templates().into_iter().flat_map(Template::files).collect();
    files.sort_unstable();
    files.dedup();
    files
}

fn new_crate(name: &str, template: Template) -> NewCrate {
    NewCrate::new(&identity(name), template, "C:/src/hapto")
}

#[test]
fn the_folder_and_flags_are_read() {
    let parse = crate::parse_as::<Options>;
    let options =
        parse(&["my-plugin", "--name", "My Plugin", "--hapto", "../hapto"]).expect("valid");
    assert_eq!(options.folder, Path::new("my-plugin"));
    assert_eq!(options.name.as_deref(), Some("My Plugin"));
    assert_eq!(options.hapto, Some(PathBuf::from("../hapto")));
    assert_eq!(options.kind, Kind::Effect, "an effect by default");
    assert!(!options.no_page, "with its page by default");
    let options = parse(&["my-synth", "--kind", "instrument", "--no-page"]).expect("valid");
    assert_eq!((options.kind, options.no_page), (Kind::Instrument, true));
    assert!(parse(&[]).is_err(), "no folder");
    assert!(parse(&["a", "b"]).is_err(), "two folders");
    assert!(parse(&["a", "--name"]).is_err(), "no name");
    assert!(parse(&["a", "--kind", "synth"]).is_err(), "no such kind");
}

#[test]
fn the_flags_choose_the_template() {
    let parse = crate::parse_as::<Options>;
    let template = |args: &[&str]| parse(args).expect("valid").template();
    assert_eq!(template(&["a"]), DEFAULT);
    let instrument = template(&["a", "--kind", "instrument", "--no-page"]);
    assert_eq!(
        instrument,
        Template {
            kind: Kind::Instrument,
            page: false
        }
    );
}

#[test]
fn a_folders_name_gives_the_crate_its_type_and_its_names() {
    let made = identity("My_Plugin 2");
    assert_eq!(made.crate_name, "my-plugin-2");
    assert_eq!(made.lib, "my_plugin_2");
    assert_eq!(made.type_name, "MyPlugin2");
    assert_eq!(made.name, "My Plugin 2");
    assert_eq!(made.vendor, "My Company");
    assert_eq!(made.id, "com.mycompany.my-plugin-2");
    assert_eq!(
        (made.subtype.as_str(), made.manufacturer.as_str()),
        ("Hhhh", "Myco"),
        "the subtype from the random bytes, each 7, the manufacturer from the vendor"
    );
}

#[test]
fn the_flags_name_the_plugin_its_vendor_and_its_id() {
    let made = Identity::new(
        "tone",
        DEFAULT,
        Some("Tone Shaper"),
        Some("Acme Audio"),
        Some("io.acme.tone"),
        [0; 16],
    )
    .expect("an identity");
    assert_eq!(
        (made.name.as_str(), made.vendor.as_str()),
        ("Tone Shaper", "Acme Audio")
    );
    assert_eq!(made.id, "io.acme.tone");
    assert_eq!(made.manufacturer, "Acme");
}

#[test]
fn names_the_template_cannot_take_are_refused() {
    for folder in ["2fast", "---", "", "plugin", "self"] {
        assert!(
            Identity::new(folder, DEFAULT, None, None, None, [0; 16]).is_err(),
            "{folder:?}"
        );
    }
    let quoted = Identity::new("tone", DEFAULT, Some("Tone \"Pro\""), None, None, [0; 16]);
    assert!(quoted.is_err(), "a quote would end a string");
    for id in ["tone", "com..tone", "Com.Acme.Tone", "com.acme.tone!"] {
        assert!(
            Identity::new("tone", DEFAULT, None, None, Some(id), [0; 16]).is_err(),
            "{id}"
        );
    }
    assert_eq!(crate_name("Über Gain").unwrap(), "ber-gain");
}

#[test]
fn names_the_generated_code_could_not_compile_are_refused() {
    // A keyword as the library's name, a type that shadows the prelude's,
    // a crate the standard library or the template depends on, and a type
    // whose own name or parameters' name a template file imports.
    for folder in [
        "refused",
        "test-host",
        "loop",
        "type",
        "gen",
        "box",
        "static",
        "option",
        "box-",
        "std",
        "core",
        "hapto-host",
        "hapto-build",
    ] {
        assert!(
            Identity::new(folder, DEFAULT, None, None, None, [0; 16]).is_err(),
            "{folder:?}"
        );
    }
    for folder in ["my-loop", "type-one", "gain", "ui"] {
        assert!(
            Identity::new(folder, DEFAULT, None, None, None, [0; 16]).is_ok(),
            "{folder:?}"
        );
    }
}

/// A name that only another kind's code uses is free.
#[test]
fn each_kind_refuses_the_names_of_its_own_code() {
    let instrument = Template {
        kind: Kind::Instrument,
        page: true,
    };
    for folder in ["voice", "sine", "poly"] {
        assert!(
            Identity::new(folder, DEFAULT, None, None, None, [0; 16]).is_ok(),
            "an effect named {folder:?}"
        );
        assert!(
            Identity::new(folder, instrument, None, None, None, [0; 16]).is_err(),
            "an instrument named {folder:?}"
        );
    }
}

/// The types a Rust file of the template imports, the plugin's own left out.
fn imported(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut statement: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if statement.is_none() && (line.starts_with("use ") || line.starts_with("pub use ")) {
            statement = Some(String::new());
        }
        let Some(open) = statement.as_mut() else {
            continue;
        };
        open.push_str(line);
        if !line.ends_with(';') {
            continue;
        }
        let done = statement.take().unwrap_or_default();
        if done.contains("{{") {
            continue;
        }
        for piece in done.trim_end_matches(';').split([',', '{', '}']) {
            let name = piece.trim().rsplit("::").next().unwrap_or_default();
            // A type, not a constant, which no type's name can clash with.
            let a_type = name.starts_with(|c: char| c.is_ascii_uppercase())
                && name.contains(|c: char| c.is_ascii_lowercase());
            if a_type {
                names.push(name.to_owned());
            }
        }
    }
    names
}

#[test]
fn a_new_crate_carries_no_juce_files() {
    // `cargo hapto juce` writes them the first time it runs, so a crate that
    // never builds through JUCE has no settings to keep up to date.
    for (path, _) in every_file() {
        assert!(!path.contains("juce"), "{path}");
    }
}

/// Each Rust file that `kind`'s crates get, with its page and without, and
/// the `juce_settings` test that `cargo hapto juce` adds to any.
fn rust_files(kind: Kind) -> Vec<(&'static str, &'static str)> {
    let juce = ("tests/juce_settings.rs", crate::juce::SETTINGS_TEST);
    let mut files: Vec<(&str, &str)> = [true, false]
        .into_iter()
        .flat_map(|page| Template { kind, page }.files())
        .filter(|(path, _)| path.ends_with(".rs"))
        .chain([juce])
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

#[test]
fn every_type_a_template_file_imports_is_taken() {
    let mut read = 0;
    for &kind in Kind::value_variants() {
        let template = Template { kind, page: true };
        for (path, text) in rust_files(kind) {
            for name in imported(text) {
                assert!(template.takes(&name), "{kind:?}: {path} imports {name}");
                read += 1;
            }
        }
    }
    assert!(read > 40, "the imports were read: {read}");
}

/// A new crate named as one of Hapto's that the template depends on would
/// collide with it in the lockfile, so each one must be a refused name.
#[test]
fn every_hapto_crate_a_template_depends_on_is_a_refused_name() {
    let manifests = every_file()
        .into_iter()
        .filter(|(path, _)| *path == "Cargo.toml");
    let mut read = 0;
    for (_, manifest) in manifests {
        for line in manifest.lines() {
            if line.contains("{{hapto}}/crates/")
                && let Some((name, _)) = line.split_once(" = ")
            {
                assert!(CRATES.contains(&name), "{name} is not in CRATES");
                read += 1;
            }
        }
    }
    assert!(read > 6, "the dependencies were read: {read}");
}

/// A name that no template uses any more refuses a plugin's name for no
/// reason. A name that every kind takes is one that every kind's code uses,
/// or the `juce_settings` test does, and a kind's own is one its code uses.
#[test]
fn every_taken_name_is_one_a_template_file_uses() {
    let words = |text: &'static str| {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
    };
    let uses = |kind: Kind, name: &str| {
        rust_files(kind)
            .iter()
            .any(|(_, text)| words(text).contains(&name))
    };
    let juce = words(crate::juce::SETTINGS_TEST);
    for name in TAKEN {
        let shared = Kind::value_variants().iter().all(|&kind| uses(kind, name));
        assert!(
            shared || juce.contains(name),
            "{name} is taken for every kind, but some kind doesn't use it"
        );
    }
    for &kind in Kind::value_variants() {
        for name in kind.template().taken {
            assert!(
                uses(kind, name),
                "{kind:?} takes {name}, which it doesn't use"
            );
            assert!(!TAKEN.contains(name), "{kind:?} takes {name} twice");
        }
    }
}

#[test]
fn the_au_subtype_is_drawn_at_random_and_the_manufacturer_is_the_vendor_s() {
    let one = Identity::new("compressor", DEFAULT, None, None, None, [1; 16]).expect("an identity");
    let two = Identity::new("compander", DEFAULT, None, None, None, [2; 16]).expect("an identity");
    assert_ne!(one.subtype, two.subtype, "two plugins of one vendor");
    assert_eq!(one.manufacturer, two.manufacturer, "one vendor's code");
    for made in [&one, &two] {
        let code = &made.subtype;
        assert_eq!(code.len(), 4, "{code}");
        assert!(code.chars().all(|c| c.is_ascii_alphanumeric()), "{code}");
        assert!(code.chars().any(|c| c.is_ascii_uppercase()), "{code}");
    }
}

#[test]
fn each_init_writes_a_fresh_version_4_class_id() {
    let id = class_id([0xff; 16]);
    assert_eq!(id, "ffffffff-ffff-4fff-bfff-ffffffffffff");
    assert_eq!(class_id([0; 16]), "00000000-0000-4000-8000-000000000000");
    let lengths: Vec<usize> = id.split('-').map(str::len).collect();
    assert_eq!(lengths, [8, 4, 4, 4, 12]);
    assert_ne!(class_id([1; 16]), class_id([2; 16]));
}

#[test]
fn an_au_code_is_four_characters_with_a_capital() {
    assert_eq!(au_code("Gain"), "Gain");
    assert_eq!(au_code("ab"), "Abxx");
    assert_eq!(au_code("3D Labs"), "3Dla");
    assert_eq!(au_code("1234 5"), "H234");
}

#[test]
fn every_placeholder_of_every_file_is_filled() {
    for template in templates() {
        let new_crate = new_crate("my-plugin", template);
        for (path, text) in template.files() {
            let rendered = new_crate.render(text);
            assert!(
                !rendered.contains("{{"),
                "{template:?}: {path} keeps a placeholder"
            );
        }
    }
    let made = identity("my-plugin");
    let instrument = Template {
        kind: Kind::Instrument,
        page: true,
    };
    let manifest = new_crate("my-plugin", instrument).render(COMMON[0].1);
    assert!(manifest.contains("name = \"my-plugin\""));
    assert!(manifest.contains(&format!("vst3-class-id = \"{}\"", made.class_id)));
    assert!(manifest.contains("path = \"C:/src/hapto/crates/host\""));
    assert!(manifest.contains("category = \"instrument\""), "the kind's");
    assert!(manifest.contains("crates/webview"), "the page's");
}

/// A plugin's own code may build a large value on the stack, which Hapto's
/// guard tests never see, so each new crate turns on Clippy's stack lints at
/// limits of its own.
#[test]
fn a_new_crate_warns_of_a_large_frame_or_array_on_the_stack() {
    for template in templates() {
        let files = template.files();
        let text = |name: &str| {
            let (_, text) = files.iter().find(|(path, _)| *path == name).expect(name);
            new_crate("my-plugin", template).render(text)
        };
        let manifest = text("Cargo.toml");
        let lints =
            "[lints.clippy]\nlarge_stack_frames = \"warn\"\nlarge_stack_arrays = \"warn\"\n";
        assert!(manifest.contains(lints), "{template:?}: {manifest}");
        let limits = text("clippy.toml");
        assert!(
            limits.contains("\nstack-size-threshold = 81920\n"),
            "{limits}"
        );
        assert!(
            limits.contains("\narray-size-threshold = 16384\n"),
            "{limits}"
        );
    }
}

/// Without it, a debug build of a new crate overflows the stack with a plain
/// value that Hapto allows, as
/// `a_new_effect_loads_the_deepest_plain_value_at_the_limit` shows.
#[test]
fn a_new_crate_s_debug_build_is_optimised_a_little() {
    for template in templates() {
        let manifest = new_crate("my-plugin", template).render(COMMON[0].1);
        assert!(
            manifest.contains("\n[profile.dev]\nopt-level = 1\n"),
            "{template:?}: {manifest}"
        );
    }
}

/// `a_new_effect_s_release_build_names_no_folder_of_its_author_s` shows what it
/// does.
#[test]
fn a_new_crate_s_release_build_trims_its_paths() {
    for template in templates() {
        let manifest = new_crate("my-plugin", template).render(COMMON[0].1);
        let release = manifest.split("\n[profile.release]\n").nth(1);
        let release = release.and_then(|rest| rest.split("\n[").next());
        assert!(
            release.is_some_and(|keys| keys.contains("\ntrim-paths = \"object\"\n")),
            "{template:?}: {manifest}"
        );
    }
}

#[test]
fn a_page_s_sections_are_written_with_the_page_alone() {
    let text = "a\n{{#page}}\nwith\n{{/page}}\n{{^page}}\nwithout\n{{/page}}\nb\n";
    assert_eq!(sections(text, true), "a\nwith\nb\n");
    assert_eq!(sections(text, false), "a\nwithout\nb\n");
    assert_eq!(sections("no sections", true), "no sections");
}

/// A section left open would leave out the rest of its file, and one inside
/// another isn't read as one.
#[test]
fn every_section_of_every_file_is_closed() {
    for (path, text) in every_file() {
        let mut open = false;
        for line in text.lines().map(str::trim) {
            match line {
                "{{#page}}" | "{{^page}}" => {
                    assert!(!open, "{path}: a section inside another");
                    open = true;
                }
                "{{/page}}" => {
                    assert!(open, "{path}: a section closed that isn't open");
                    open = false;
                }
                _ => assert!(
                    !line.contains("{{#") && !line.contains("{{^") && !line.contains("{{/"),
                    "{path}: a marker that isn't a line of its own: {line}"
                ),
            }
        }
        assert!(!open, "{path}: a section left open");
    }
}

#[test]
fn each_kind_is_written_with_its_own_files_and_the_page_s_when_asked() {
    for template in templates() {
        let files: Vec<&str> = template.files().iter().map(|(path, _)| *path).collect();
        for path in [
            "Cargo.toml",
            "clippy.toml",
            "src/lib.rs",
            "src/bin/standalone.rs",
            "tests/plugin.rs",
        ] {
            assert!(files.contains(&path), "{template:?}: {path}");
        }
        let page = [
            "build.rs",
            "page/src/main.tsx",
            "page/src/generated/hapto.ts",
        ];
        for path in page {
            assert_eq!(files.contains(&path), template.page, "{template:?}: {path}");
        }
        let mut unique = files.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            files.len(),
            "{template:?}: a file written twice"
        );
    }
}

/// A value of a kind's that no shared file names reaches no crate.
#[test]
fn every_kind_placeholder_is_one_a_shared_file_names() {
    let shared: Vec<&str> = COMMON.iter().map(|(_, text)| *text).collect();
    for template in templates() {
        let new_crate = new_crate("my-plugin", template);
        for (key, _) in &new_crate.values {
            if key.starts_with("{{kind.") {
                assert!(shared.iter().any(|text| text.contains(key)), "{key}");
            }
        }
    }
}

/// A crate's docs read what its plugin is from its manifest, so the two
/// cannot differ.
#[test]
fn a_crate_s_docs_open_with_its_manifest_s_description() {
    for &kind in Kind::value_variants() {
        let files = Template { kind, page: true }.files();
        let text = |path: &str| {
            let file = files.iter().find(|(written, _)| *written == path);
            file.unwrap_or_else(|| panic!("{kind:?} writes {path}")).1
        };
        let described = "description = \"{{name}}: {{kind.description}}\"";
        assert!(text("Cargo.toml").contains(described), "{kind:?}");
        let lib = text("src/lib.rs");
        assert!(lib.contains("env!(\"CARGO_PKG_DESCRIPTION\")"), "{kind:?}");
        assert!(!lib.contains(kind.template().description), "{kind:?}");
    }
}

/// The page's knob turns the parameter that the kind names, and its switch
/// the bypass, so the kind's code declares both, by the key and the name that
/// the page's map lists them under.
#[test]
fn each_kind_s_page_controls_parameters_that_it_declares() {
    for (&kind, key, name) in Kind::value_variants().iter().flat_map(|kind| {
        let template = kind.template();
        [
            (kind, template.knob, template.knob_name),
            (kind, "bypass", "Bypass"),
        ]
    }) {
        let template = Template { kind, page: true };
        let file = |wanted: &str| {
            let text = template
                .files()
                .into_iter()
                .find(|(path, _)| *path == wanted)
                .map(|(_, text)| text)
                .expect(wanted);
            new_crate("my-plugin", template).render(text)
        };
        let code: String = file("src/lib.rs").split_whitespace().collect();
        assert!(
            code.contains(&format!("#[param(\"{key}\",\"{name}\",")),
            "{kind:?}: {key}"
        );
        let listed = format!("  \"{key}\": {{\n    index: ");
        let map = file("page/src/generated/hapto.ts");
        assert!(map.contains(&listed), "{kind:?}: {key}");
        assert!(
            map.contains(&format!("    name: \"{name}\",")),
            "{kind:?}: {name}"
        );
    }
}

/// A crate without its page builds no web view: nothing it gets names one.
#[test]
fn a_crate_without_its_page_names_no_web_view() {
    for template in templates().into_iter().filter(|template| !template.page) {
        let new_crate = new_crate("my-plugin", template);
        for (path, text) in template.files() {
            let rendered = new_crate.render(text);
            for web in [
                "hapto-webview",
                "hapto_webview",
                "hapto-build",
                "[build-dependencies]",
            ] {
                assert!(!rendered.contains(web), "{template:?}: {path} names {web}");
            }
        }
    }
}

/// A file in `template/` that no template writes is one that no crate gets.
#[test]
fn every_file_in_the_template_folder_is_written() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("template");
    let written: Vec<&str> = every_file().iter().map(|(_, text)| *text).collect();
    let mut read = 0;
    let mut folders = vec![folder];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(&dir).expect("readable") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("text");
            let text = text.replace("\r\n", "\n");
            let used = written.contains(&text.as_str())
                || text == crate::juce::SETTINGS_TEST
                || Kind::value_variants()
                    .iter()
                    .any(|kind| kind.template().about == text);
            assert!(used, "{} is written by no template", path.display());
            read += 1;
        }
    }
    assert!(read > 15, "the folder was read: {read}");
}

#[test]
fn a_new_crate_is_written_only_into_a_new_or_empty_folder() {
    let dir = temp("write");
    let new_crate = new_crate("write", DEFAULT);
    write(&dir, &new_crate).expect("a new folder");
    for (path, _) in DEFAULT.files() {
        assert!(dir.join(path).is_file(), "{path}");
    }
    assert!(write(&dir, &new_crate).is_err(), "not empty now");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_git_alone_holds_takes_the_new_crate() {
    // As after `git init`, then `cargo hapto init .`.
    let dir = temp("git-only");
    std::fs::create_dir_all(dir.join(".git")).expect("made");
    let template = Template {
        kind: Kind::Instrument,
        page: false,
    };
    write(&dir, &new_crate("git-only", template)).expect("only .git");
    assert!(dir.join("Cargo.toml").is_file());
    assert!(!dir.join("page").exists(), "no page");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_folder_s_name_is_read_from_a_dot_or_a_dot_dot_too() {
    // Tests run in the crate's own folder, `crates/cli`.
    assert_eq!(folder_name(Path::new(".")).unwrap(), "cli");
    assert_eq!(folder_name(Path::new("./")).unwrap(), "cli");
    assert_eq!(folder_name(Path::new("..")).unwrap(), "crates");
    assert_eq!(
        folder_name(Path::new("new/my-plugin")).unwrap(),
        "my-plugin",
        "a folder not made yet"
    );
}

#[test]
fn init_refuses_a_name_the_bundle_or_the_module_cannot_take() {
    // A crate whose module would be a device's name does not link on
    // Windows, and a name that leaves no file cannot name the bundle.
    for folder in ["con", "com1", "aux"] {
        let refused = Identity::new(folder, DEFAULT, None, None, None, [0; 16]).expect_err(folder);
        assert!(
            format!("{refused:#}").contains("device"),
            "{folder}: {refused}"
        );
    }
    let refused = Identity::new("tone", DEFAULT, Some("..."), None, None, [0; 16]);
    assert!(refused.is_err(), "no file name is left of it");
    let refused = Identity::new("tone", DEFAULT, Some("Aux.Send"), None, None, [0; 16]);
    assert!(refused.is_err(), "the bundle would be the AUX device");
}

#[test]
fn a_vendor_with_no_letters_cannot_make_the_default_id() {
    let refused =
        Identity::new("tone", DEFAULT, None, Some("_"), None, [0; 16]).expect_err("com..tone");
    assert!(
        format!("{refused:#}").contains("--id"),
        "says to give one: {refused}"
    );
    let given = Identity::new(
        "tone",
        DEFAULT,
        None,
        Some("_"),
        Some("io.acme.tone"),
        [0; 16],
    );
    assert!(given.is_ok(), "an id given needs no vendor's letters");
}

/// A crate that `init` wrote with this checkout's crates, in a temporary
/// folder of its own, because `temp` empties the folder that it returns.
struct Written {
    name: String,
    dir: PathBuf,
    target: PathBuf,
}

impl Written {
    /// Writes the crate `name` from `template` in a folder that `folder`
    /// names.
    fn new(folder: &str, name: &str, template: Template) -> Written {
        let dir = temp(folder).join(name);
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let checkout = std::path::absolute(checkout).expect("a path");
        let hapto = checkout.to_string_lossy().replace('\\', "/");
        let made = Identity::new(name, template, None, None, None, [7; 16]).expect("an identity");
        write(&dir, &NewCrate::new(&made, template, &hapto)).expect("written");
        Written {
            name: name.to_owned(),
            dir,
            target: checkout.join("target/hapto/init-e2e"),
        }
    }

    /// Returns Cargo with `args`, in the crate's folder. An unused import or
    /// another warning in a new crate is the template's fault, or the quick
    /// start's, so the crate builds with warnings denied.
    fn cargo(&self, args: &[&str]) -> std::process::Command {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = std::process::Command::new(cargo);
        command
            .args(args)
            .env("CARGO_TARGET_DIR", &self.target)
            .env("RUSTFLAGS", "-D warnings")
            .current_dir(&self.dir);
        command
    }

    /// Returns why the crate fails: when its code isn't as rustfmt writes it,
    /// Clippy warns of it with the lints that its manifest turns on, or it
    /// doesn't build with no warning and pass its tests.
    fn passes(&self) -> Result<(), String> {
        let name = &self.name;
        let succeeds = |args: &[&str], what: &str| match self.cargo(args).status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("{name}: {what}: {status}")),
            Err(error) => Err(format!("{name}: cargo: {error}")),
        };
        succeeds(&["fmt", "--check"], "its code isn't as rustfmt writes it")?;
        succeeds(
            &["clippy", "--all-targets", "--quiet"],
            "Clippy warns of its code",
        )?;
        succeeds(&["test", "--quiet"], "its tests")
    }

    /// Builds the crate's app, which writes the page's bindings from the
    /// plugin's code, and returns their writer.
    fn writer(&self) -> Result<crate::page_bindings::Writer, String> {
        let name = &self.name;
        let app = format!("{name}-standalone");
        let build = &["build", "--bin", &app, "--features", "standalone"];
        let artifacts = crate::tool::build(&mut self.cargo(build))
            .map_err(|error| format!("{name}: its app: {error:#}"))?;
        let (exe, _) = crate::tool::executable(&artifacts, &app).map_err(|e| format!("{e:#}"))?;
        Ok(crate::page_bindings::Writer::new(exe, &self.target, name))
    }

    /// Returns why the crate's page fails: when npm can't install its
    /// packages, or it doesn't type-check and build.
    fn page_builds(&self) -> Result<(), String> {
        // One at a time, because each installs the packages of the checkout's
        // own page when that folder has none.
        static NPM: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = NPM
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::page::build(&self.dir.join("page"))
            .map_err(|error| format!("{}: its page: {error:#}", self.name))
    }
}

/// Writes a crate from `template` with this checkout's crates, and returns
/// why it fails: when it doesn't build with no warning, its code isn't as
/// rustfmt writes it, its tests fail, its page's map isn't the one that its
/// app writes, or its page doesn't type-check and build.
fn builds_and_passes_its_tests(name: &str, template: Template) -> Result<(), String> {
    let written = Written::new(name, name, template);
    written.passes()?;
    if template.page {
        written
            .writer()?
            .check(&written.dir.join("page"))
            .map_err(|error| format!("{name}: {error:#}"))?;
        written.page_builds()?;
    }
    Ok(())
}

/// Each crate that `init` writes, of each kind, with its page and without
/// it, builds with no warning, is as rustfmt writes it, and passes its
/// tests, and a page's map is its declarations', and the page type-checks
/// and builds.
///
/// The full CI run runs it on Windows, Linux and macOS, and `cargo test -p
/// cargo-hapto -- --ignored` by hand, in minutes the first time because the
/// crates build in a target folder of their own. It needs Node and the
/// network, because npm installs each new page's packages.
#[test]
#[ignore = "builds a whole plugin crate of each template"]
fn every_template_builds_and_passes_its_tests() {
    let failures: Vec<String> = templates()
        .into_iter()
        .filter_map(|template| {
            let kind = format!("{:?}", template.kind).to_lowercase();
            let name = if template.page {
                format!("e2e-{kind}")
            } else {
                format!("e2e-{kind}-no-page")
            };
            builds_and_passes_its_tests(&name, template).err()
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// One file's changes, from a `diff` block of the quick start: the file, and
/// for each hunk the lines it finds and the lines it leaves in their place.
struct Diff {
    file: String,
    hunks: Vec<(Vec<String>, Vec<String>)>,
}

/// Returns the `diff` blocks of `page`. A block names its file in a `+++`
/// line ahead of its hunks. A line of a hunk starts with a space when it
/// stays, `-` when it goes and `+` when it comes, and `@@` starts the next
/// hunk.
fn diffs(page: &str) -> Vec<Diff> {
    let mut found: Vec<Diff> = Vec::new();
    let (mut inside, mut headed) = (false, false);
    for line in page.lines() {
        if !inside {
            inside = line == "```diff";
            continue;
        }
        if line == "```" {
            (inside, headed) = (false, false);
        } else if !headed {
            if let Some(file) = line.strip_prefix("+++ ") {
                found.push(Diff {
                    file: file.to_owned(),
                    hunks: Vec::new(),
                });
                headed = true;
            } else {
                assert!(
                    line.starts_with("--- "),
                    "a block names its file first: {line:?}"
                );
            }
        } else {
            let diff = found.last_mut().expect("headed");
            if line == "@@" {
                diff.hunks.push((Vec::new(), Vec::new()));
                continue;
            }
            let (old, new) = diff.hunks.last_mut().expect("a hunk starts with @@");
            // A blank line that stays loses its space to an editor that trims.
            let (mark, text) = if line.is_empty() {
                (" ", "")
            } else {
                line.split_at(1)
            };
            match mark {
                " " => {
                    old.push(text.to_owned());
                    new.push(text.to_owned());
                }
                "-" => old.push(text.to_owned()),
                "+" => new.push(text.to_owned()),
                _ => panic!("{}: a line with no mark: {line:?}", diff.file),
            }
        }
    }
    found
}

impl Diff {
    /// Makes the changes to the file in `dir`. Each hunk's lines are in the
    /// file once, so a hunk that the template has moved away from fails here.
    fn apply(&self, dir: &Path) {
        let path = dir.join(&self.file);
        let text = std::fs::read_to_string(&path).expect("the file the block names");
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        for (old, new) in &self.hunks {
            let places: Vec<usize> = (0..=lines.len().saturating_sub(old.len()))
                .filter(|&at| lines[at..at + old.len()] == old[..])
                .collect();
            let [at] = places[..] else {
                panic!(
                    "{}: in the file {} times: {old:#?}",
                    self.file,
                    places.len()
                );
            };
            lines.splice(at..at + old.len(), new.iter().cloned());
        }
        std::fs::write(&path, lines.join("\n") + "\n").expect("written");
    }
}

/// Writes a new effect in a folder that `folder` names and makes the quick
/// start's change to it, from the page's `diff` blocks. The crate is
/// `my-plugin`, whose type the blocks name.
fn quick_start_effect(folder: &str) -> Written {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/quick-start.md");
    let page = std::fs::read_to_string(page).expect("the quick start");
    let diffs = diffs(&page);
    let files: Vec<&str> = diffs.iter().map(|diff| diff.file.as_str()).collect();
    assert_eq!(
        files,
        ["src/lib.rs", "page/src/main.tsx", "tests/plugin.rs"],
        "the files that the page changes"
    );
    let written = Written::new(folder, "my-plugin", DEFAULT);
    for diff in &diffs {
        diff.apply(&written.dir);
    }
    written
}

/// Each `diff` block of the quick start finds its lines in the effect that
/// `init` writes. It builds nothing, so it runs with every other test, and a
/// change to the template that the page doesn't follow fails at once.
#[test]
fn the_quick_start_s_blocks_apply_to_a_new_effect() {
    quick_start_effect("quick-start-blocks");
}

/// The change that the quick start makes to a new effect is one that the
/// effect takes: the changed crate builds with no warning, is as rustfmt
/// writes it, passes its tests, and lists the new parameter in the bindings
/// that its app writes, with which its page type-checks and builds.
///
/// It runs where `every_template_builds_and_passes_its_tests` does.
#[test]
#[ignore = "builds a whole plugin crate"]
fn the_quick_start_s_change_builds_in_a_new_effect() {
    let written = quick_start_effect("quick-start");
    written.passes().expect("the changed crate");
    // The app's text, written here and not through `Writer::write`, which
    // refuses a file out of date in CI.
    let writer = written.writer().expect("its app");
    let bindings = writer.bindings().expect("its bindings");
    assert!(bindings.contains("\"pan\": {"), "{bindings}");
    let file = written.dir.join("page/src/generated/hapto.ts");
    std::fs::write(file, &bindings).expect("written");
    written.page_builds().expect("the changed page");
}

/// A test of a new crate named `deep-value`: a project with a plain value of
/// 8 KiB inside seven structs loads on the stack of a Windows program's main
/// thread. The structs come after it, from `deep_value`.
const DEEP_VALUE: &str = r#"use deep_value::DeepValue;
use hapto_host::{Driver, Parts};
use serde::{Deserialize, Serialize};

#[test]
fn a_deep_value_loads_on_a_stack_of_1_mib() {
    let load = || {
        let mut first = Parts::for_plugin::<DeepValue>().unwrap().1;
        let value = first.saved_value("deep", Level1::default()).unwrap();
        let mut moved = Level1::default();
        moved.inner.inner.inner.inner.inner.inner.steps[3][5] = [0.5; 4];
        value.set(moved.clone());
        first.sync();
        let block = first.saved().save();

        let mut second = Parts::for_plugin::<DeepValue>().unwrap().1;
        let driver = Driver::of(&second);
        let reopened = second.saved_value("deep", Level1::default()).unwrap();
        second.saved().load(&block).unwrap();
        driver.tick();
        assert!(reopened.get() == moved);
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    thread.spawn(load).unwrap().join().unwrap();
}
"#;

/// Returns the source of the test of a deep value, with its seven structs.
fn deep_value() -> String {
    let mut source = DEEP_VALUE.to_owned();
    for level in 1..=7 {
        let field = match level {
            7 => "steps: [[[f32; 4]; 32]; 16]".to_owned(),
            _ => format!("inner: Level{}", level + 1),
        };
        source += "\n#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]\n";
        source += &format!("struct Level{level} {{\n    {field},\n}}\n");
    }
    source
}

/// A new effect holds the largest plain value that Hapto makes, seven structs
/// deep, with no warning from Clippy and no stack overflow in its debug build.
/// Without the dev profile and the lint's limit that `init` writes, it fails
/// both.
///
/// It runs where `every_template_builds_and_passes_its_tests` does.
#[test]
#[ignore = "builds a whole plugin crate"]
fn a_new_effect_loads_the_deepest_plain_value_at_the_limit() {
    let effect = Template {
        kind: Kind::Effect,
        page: false,
    };
    let written = Written::new("deep-value", "deep-value", effect);
    let manifest = written.dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("the manifest");
    let table = "[dev-dependencies]\n";
    assert!(text.contains(table), "{text}");
    let serde = "serde = { version = \"1\", features = [\"derive\"] }\n";
    let text = text.replace(table, &format!("{table}{serde}"));
    std::fs::write(&manifest, text).expect("written");
    let test = written.dir.join("tests/deep_value.rs");
    std::fs::write(test, deep_value()).expect("written");
    written.passes().expect("the crate with a deep value");
}

/// No file of the VST3 bundle that `cargo hapto build` makes of a new effect
/// holds a path that Rust, or on macOS the linker, writes there by default:
/// one in the crate's own folder, in this checkout's, or in the home folder,
/// which holds Cargo's copies of the dependencies.
///
/// It builds without the release profile's fat LTO and single codegen unit,
/// which take most of the build's time and change no path.
#[test]
#[ignore = "builds a whole plugin crate"]
fn a_new_effect_s_release_bundle_names_no_folder_of_its_author_s() {
    use crate::bundle::{self, Output, Profile};
    use crate::workspace::Workspace;
    let effect = Template {
        kind: Kind::Effect,
        page: true,
    };
    let written = Written::new("trimmed", "my-trimmed", effect);
    // Cargo takes a profile from its own configuration before the manifest's.
    let quick = "[profile.release]\nlto = \"off\"\ncodegen-units = 16\n";
    let settings = written.dir.join(".cargo");
    std::fs::create_dir_all(&settings).expect("made");
    std::fs::write(settings.join("config.toml"), quick).expect("written");
    let workspace = Workspace::read(&written.dir).expect("the crate's workspace");
    let plugin = workspace.plugin(None, &written.dir).expect("the plugin");
    let only = [Output::Vst3];
    let bundles = bundle::build(
        &workspace,
        &plugin,
        false,
        Profile::Release,
        &only,
        bundle::Purpose::Author(&[]),
    )
    .expect("the release bundle");
    let bundle = bundles.vst3.expect("the VST3 bundle").path;

    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    let checkout = crates.and_then(Path::parent).expect("the checkout");
    let home = std::env::home_dir().expect("a home folder");
    let mut read = 0;
    let mut folders = vec![bundle];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("readable") {
            let file = entry.expect("an entry").path();
            if file.is_dir() {
                folders.push(file);
                continue;
            }
            let bytes = std::fs::read(&file).expect("the file's bytes");
            read += 1;
            for folder in [written.dir.as_path(), checkout, &home] {
                let native = folder.to_string_lossy().into_owned();
                let slashed = native.replace('\\', "/");
                for path in [native, slashed] {
                    let holds = holds(&bytes, path.as_bytes());
                    assert!(!holds, "{} holds {path}", file.display());
                }
            }
        }
    }
    assert!(read > 0, "the bundle holds no file");
}

/// Returns whether `bytes` holds `text`, in any mix of ASCII cases.
fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window.eq_ignore_ascii_case(text))
}

/// A new effect whose manifest says that its app ships gets the app from
/// `cargo hapto build`, narrowed to it: the program is where the app's
/// layout puts it on this system, and it starts from there, which it shows
/// by writing the page's bindings. On macOS `codesign` accepts the app
/// bundle, whose program holds the code for both kinds of Mac.
///
/// It runs where `every_template_builds_and_passes_its_tests` does, and
/// builds in the new crate's own target folder, as the command does.
#[test]
#[ignore = "builds a whole plugin crate"]
fn the_app_of_a_new_effect_is_laid_out_and_starts() {
    use crate::bundle::{self, Output, Profile};
    use crate::workspace::Workspace;
    let effect = Template {
        kind: Kind::Effect,
        page: false,
    };
    let written = Written::new("app-layout", "my-app", effect);
    let manifest = written.dir.join("Cargo.toml");
    let table = "[package.metadata.hapto]\n";
    let text = std::fs::read_to_string(&manifest).expect("the manifest");
    assert!(text.contains(table), "{text}");
    let ships = text.replace(table, &format!("{table}standalone = true\n"));
    std::fs::write(&manifest, ships).expect("written");
    let workspace = Workspace::read(&written.dir).expect("the crate's workspace");
    let plugin = workspace.plugin(None, &written.dir).expect("the plugin");
    let only = [Output::Standalone];
    let bundles = bundle::build(
        &workspace,
        &plugin,
        true,
        Profile::Debug,
        &only,
        bundle::Purpose::Author(&[]),
    )
    .expect("the app built");
    assert!(bundles.vst3.is_none(), "narrowed to the app");
    let file = bundle::file_name(&plugin.name).expect("a file name");
    let root = workspace.target.join("bundle");
    let (app, program) = if cfg!(target_os = "macos") {
        let app = root.join(format!("{file}.app"));
        let program = app.join("Contents").join("MacOS").join(&file);
        (app, program)
    } else {
        let app = root.join(&file);
        let program = app.join(format!("{file}{}", std::env::consts::EXE_SUFFIX));
        (app, program)
    };
    assert!(program.is_file(), "{}", program.display());
    if cfg!(target_os = "macos") {
        let signed = std::process::Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(&app)
            .status()
            .expect("codesign runs");
        assert!(signed.success(), "codesign accepts {}", app.display());
    }
    let started = crate::page_bindings::Writer::new(program, &workspace.target, &written.name);
    let bindings = started.bindings().expect("the program starts from the app");
    assert!(bindings.contains("gain"), "{bindings}");
}

#[test]
fn the_next_step_quotes_a_folder_with_a_space_and_skips_the_one_it_ran_in() {
    use std::path::Path;
    assert_eq!(cd_line(Path::new("Tone Shaper")), "  cd \"Tone Shaper\"\n");
    assert_eq!(cd_line(Path::new("tone-shaper")), "  cd tone-shaper\n");
    assert_eq!(cd_line(Path::new(".")), "");
}
