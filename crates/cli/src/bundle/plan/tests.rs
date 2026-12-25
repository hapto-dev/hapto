//! A run lays out every output that the crate declares unless `--format`
//! narrows it, and a run that names an output that the crate has none of is
//! refused.

use std::path::PathBuf;

use super::{
    AppStep, Output, Plan, refuse_arch, refuse_install_of_the_app_alone, refuse_no_component,
    refuse_undeclared,
};
use crate::bundle::component::Component;
use crate::bundle::layout::COMPONENT;
use crate::bundle::{Bundle, Bundles, ComponentBundle, Folder, Format, Processor};
use crate::workspace::Plugin;

#[test]
fn a_run_lays_out_every_output_unless_it_is_narrowed() {
    let all = Plan {
        vst3: true,
        component: true,
        app: AppStep::LayOut,
    };
    assert_eq!(Plan::of(&[], true), all);
    assert_eq!(
        Plan::of(&[Output::Vst3, Output::Au], true),
        Plan {
            app: AppStep::Leave,
            ..all
        }
    );
    let app = Plan::of(&[Output::Standalone], true);
    assert_eq!(
        app,
        Plan {
            vst3: false,
            component: false,
            app: AppStep::LayOut,
        }
    );
    assert!(!app.module(), "the app alone needs no module");
    assert!(Plan::of(&[Output::Au], true).module());
    assert!(Plan::of(&[Output::Vst3], true).module());
}

#[test]
fn an_app_that_the_manifest_doesn_t_ship_is_removed_unless_the_run_is_narrowed_to_others() {
    assert_eq!(Plan::of(&[], false).app, AppStep::Remove);
    assert_eq!(Plan::of(&[Output::Vst3], false).app, AppStep::Leave);
    assert_eq!(
        Plan::of(&[Output::Vst3, Output::Au], false).app,
        AppStep::Leave
    );
}

#[test]
fn a_format_that_the_crate_doesn_t_declare_is_refused_before_the_build() {
    let plugin = Plugin::for_tests("gain", "Gain", "/w/gain");
    let refused = refuse_undeclared(&[Output::Standalone], &plugin, Format::Pe)
        .expect_err("the app doesn't ship");
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("gain") && refused.contains("standalone = true"),
        "{refused}"
    );
    let ships = Plugin {
        ships_standalone: true,
        ..plugin.clone()
    };
    refuse_undeclared(&[Output::Standalone], &ships, Format::Pe).expect("declared");
    for format in [Format::Pe, Format::Elf] {
        let refused = refuse_undeclared(&[Output::Au], &plugin, format).expect_err("no component");
        assert!(format!("{refused:#}").contains("macOS"), "{refused:#}");
    }
    refuse_undeclared(&[Output::Au], &plugin, Format::MachO).expect("the module decides");
    refuse_undeclared(&[], &plugin, Format::Pe).expect("a run that isn't narrowed");
    refuse_undeclared(&[Output::Vst3], &plugin, Format::Elf).expect("every crate's");
}

#[test]
fn a_processor_is_refused_off_windows_and_for_the_app_alone() {
    let arm = [Processor::Arm64Ec];
    refuse_arch(&arm, &[], Format::Pe).expect("a VST3 bundle");
    refuse_arch(&arm, &[Output::Vst3, Output::Standalone], Format::Pe).expect("a bundle too");
    for (only, format, named) in [
        (&[][..], Format::MachO, "Apple silicon and Intel Macs"),
        (&[], Format::Elf, "this computer's processor"),
        (&[Output::Standalone], Format::Pe, "--format standalone"),
    ] {
        let refused = refuse_arch(&arm, only, format).expect_err(named);
        assert!(refused.to_string().contains(named), "{refused}");
        refuse_arch(&[], only, format).expect("no processor named");
    }
}

#[test]
fn an_install_of_a_run_narrowed_to_the_app_alone_is_refused() {
    let app = [Output::Standalone];
    for folder in [Folder::User, Folder::System] {
        let refused = refuse_install_of_the_app_alone(&app, Some(folder)).expect_err("no bundle");
        assert!(format!("{refused:#}").contains("--format standalone"));
        refuse_install_of_the_app_alone(&[], Some(folder)).expect("every output");
        let with_a_bundle = [Output::Standalone, Output::Vst3];
        refuse_install_of_the_app_alone(&with_a_bundle, Some(folder)).expect("a bundle too");
    }
    refuse_install_of_the_app_alone(&app, None).expect("no install");
}

#[test]
fn a_run_narrowed_to_the_component_is_refused_when_the_module_exports_none() {
    let plugin = Plugin::for_tests("gain", "Gain", "/w/gain");
    let none = Bundles::default();
    let refused = refuse_no_component(&[Output::Au], &none, &plugin).expect_err("no component");
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("gain") && refused.contains("`au`"),
        "{refused}"
    );
    refuse_no_component(&[], &none, &plugin).expect("a run that isn't narrowed");
    refuse_no_component(&[Output::Vst3], &none, &plugin).expect("narrowed to another");
    let record = b"hapto-au 1\0aufx\0SmGn\0Hapt\0Hapto\0Gain\0Effect\0";
    let with = Bundles {
        component: Some(ComponentBundle {
            bundle: Bundle {
                path: PathBuf::from("target/bundle/Gain.component"),
                layout: &COMPONENT,
            },
            component: Component::parse(record).expect("a record"),
        }),
        ..Bundles::default()
    };
    refuse_no_component(&[Output::Au], &with, &plugin).expect("the module exports one");
}
