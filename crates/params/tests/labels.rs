//! A choice whose labels a function returns: the same texts, rules and
//! binding as a choice whose labels are a list.

use hapto_params::{
    BindError, Choice, ChoiceDecl, Choices, DeclError, Declarer, Kind, Labels, ParamDecl, ParamSet,
    Params,
};

const VOICES: Labels = Labels::from_fn(4, |index| match index {
    0 => "1 voice".to_owned(),
    _ => format!("{} voices", index + 1),
});

const WRITTEN_OUT: Labels = Labels::new(&["1 voice", "2 voices", "3 voices", "4 voices"]);

/// A number of voices, from 1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Voices(usize);

impl Choices for Voices {
    const LABELS: Labels = VOICES;

    fn from_index(index: usize) -> Self {
        Voices(index.min(3) + 1)
    }

    fn index(self) -> usize {
        self.0 - 1
    }
}

struct Synth {
    voices: Choice<Voices>,
}

impl Params for Synth {
    fn declare(p: &mut Declarer) -> Self {
        Synth {
            voices: p.add(ChoiceDecl::new("voices", "Voices", Voices(4))),
        }
    }
}

fn decl(labels: Labels) -> ParamDecl {
    ParamDecl::new("voices", "Voices", Kind::Choice(labels), 0.0)
}

#[test]
fn labels_read_the_same_from_a_function_as_from_a_list() {
    for labels in [VOICES, WRITTEN_OUT] {
        assert_eq!(labels.len(), 4);
        assert!(!labels.is_empty());
        assert_eq!(labels.get(0).as_deref(), Some("1 voice"));
        assert_eq!(labels.get(3).as_deref(), Some("4 voices"));
        assert_eq!(labels.get(4), None);
        let all: Vec<_> = labels.iter().collect();
        assert_eq!(all, ["1 voice", "2 voices", "3 voices", "4 voices"]);
        assert_eq!(
            format!("{labels:?}"),
            r#"["1 voice", "2 voices", "3 voices", "4 voices"]"#
        );
    }
    assert!(Labels::new(&[]).is_empty());
    assert!(!Labels::new(&["Only"]).is_empty());
}

#[test]
fn labels_are_equal_by_their_texts() {
    assert_eq!(VOICES, WRITTEN_OUT);
    assert_eq!(WRITTEN_OUT, VOICES);
    assert_ne!(VOICES, Labels::new(&["1 voice", "2 voices", "3 voices"]));
    let other = Labels::from_fn(4, |index| format!("{} voices", index + 1));
    assert_ne!(VOICES, other, "the first text differs");
}

#[test]
fn a_function_s_labels_show_and_read_back_as_a_list_s_do() {
    for decl in [decl(VOICES), decl(WRITTEN_OUT)] {
        assert_eq!(decl.kind.steps(), 4);
        assert_eq!(decl.kind.end(), 3.0);
        for (value, label) in [(0.0, "1 voice"), (2.0, "3 voices"), (9.0, "4 voices")] {
            assert_eq!(decl.format_real(value), label);
        }
        assert_eq!(decl.parse_real("3 voices", 0.0), Some(2.0));
        assert_eq!(decl.parse_real(" 3 VOICES ", 0.0), Some(2.0), "any case");
        // An unknown label keeps the current value.
        assert_eq!(decl.parse_real("5 voices", 1.0), Some(1.0));
    }
}

#[test]
fn a_function_s_labels_keep_the_rules_of_a_list_s() {
    let refused = |labels| ParamSet::from_decls([decl(labels)]).err();
    let key = "voices";
    assert_eq!(
        refused(Labels::from_fn(1, |_| "Only".to_owned())),
        Some(DeclError::TooFewChoices(key))
    );
    assert_eq!(
        refused(Labels::from_fn(3, |index| "x".repeat(2 - index))),
        Some(DeclError::EmptyChoiceLabel(key))
    );
    assert_eq!(
        refused(Labels::from_fn(3, |index| format!("{index} "))),
        Some(DeclError::PaddedChoiceLabel { key, label: "0 " })
    );
    // The third label is the first in another case.
    assert_eq!(
        refused(Labels::from_fn(3, |index| ["Low", "High", "LOW"][index].to_owned())),
        Some(DeclError::DuplicateChoiceLabel { key, label: "LOW" })
    );
    assert_eq!(refused(VOICES), None);
    // Only ASCII case is ignored, so these two are different labels.
    assert_eq!(
        refused(Labels::from_fn(2, |index| ["É", "é"][index].to_owned())),
        None
    );
}

#[test]
fn a_bad_label_is_reported_before_a_choice_s_other_mistakes() {
    let clash = Labels::from_fn(2, |index| ["Fast", "FAST"][index].to_owned());
    for labels in [clash, Labels::new(&["Fast", "FAST"])] {
        // A choice can't be the bypass either.
        let refused = ParamSet::from_decls([decl(labels).as_bypass()]).err();
        assert_eq!(
            refused,
            Some(DeclError::DuplicateChoiceLabel {
                key: "voices",
                label: "FAST"
            })
        );
    }
}

#[test]
fn a_count_is_refused_past_the_last_index_that_an_f32_holds() {
    let labels = |count| Labels::from_fn(count, |index| index.to_string());
    let most = labels(1 << 24);
    assert_eq!(most.len(), 16_777_216);
    let last = Kind::Choice(most).end();
    assert_eq!((last, last - 1.0), (16_777_215.0, 16_777_214.0));
    assert!(std::panic::catch_unwind(|| labels((1 << 24) + 1)).is_err());
}

#[test]
fn a_typed_declaration_is_refused_for_a_function_s_label_when_the_set_is_built() {
    /// Two labels that differ only in case.
    #[derive(Debug, Clone, Copy)]
    struct Clash;

    impl Choices for Clash {
        const LABELS: Labels = Labels::from_fn(2, |index| ["Fast", "FAST"][index].to_owned());

        fn from_index(_: usize) -> Self {
            Clash
        }

        fn index(self) -> usize {
            0
        }
    }

    struct Clashing;

    impl Params for Clashing {
        fn declare(p: &mut Declarer) -> Self {
            // A constant can count the labels but not read them.
            const SPEED: ChoiceDecl<Clash> = ChoiceDecl::new("speed", "Speed", Clash).checked();
            p.add(SPEED);
            Clashing
        }
    }

    assert_eq!(
        ParamSet::declare::<Clashing>().err(),
        Some(DeclError::DuplicateChoiceLabel {
            key: "speed",
            label: "FAST"
        })
    );
}

#[test]
fn a_typed_choice_declares_and_binds_with_a_function_s_labels() {
    let (set, synth) = ParamSet::declare::<Synth>().expect("a valid declaration");
    assert_eq!(synth.voices.get(), Voices(4));
    let ui = set.take_ui().expect("the first UI handle");
    ui.write(&synth.voices, Voices(2));
    assert_eq!(synth.voices.get(), Voices(2));

    // A set that a person declared by hand binds by the labels' texts.
    let by_hand = ParamSet::from_decls([decl(WRITTEN_OUT)]).expect("valid");
    let voices: Choice<Voices> = by_hand.bind("voices").expect("the same labels");
    assert_eq!(voices.get(), Voices(1));
    let other = Labels::from_fn(4, |index| format!("{index}"));
    let other = ParamSet::from_decls([decl(other)]).expect("valid");
    assert_eq!(
        other.bind::<Choice<Voices>>("voices").err(),
        Some(BindError::LabelsDiffer("voices"))
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a choice's label function must not run on the audio thread")]
fn a_label_function_is_refused_on_the_audio_thread() {
    let _audio = hapto_params::audio_thread::enter();
    let _ = VOICES.get(0);
}

#[test]
fn a_list_s_labels_and_a_function_s_count_read_on_the_audio_thread() {
    let _audio = hapto_params::audio_thread::enter();
    assert_eq!(VOICES.len(), 4);
    assert_eq!(decl(VOICES).kind.snap(1.4), Some(1.0));
    assert_eq!(WRITTEN_OUT.get(1).as_deref(), Some("2 voices"));
}
