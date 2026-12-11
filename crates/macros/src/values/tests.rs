//! What `#[derive(ValueFields)]` refuses, by its message, and what it writes
//! for a struct that it takes.

use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::DeriveInput;

use super::fields;

/// Derives `ValueFields` for `item`, and returns the messages of its errors.
fn refusals(item: Tokens) -> Vec<String> {
    let input: DeriveInput = syn::parse2(item).expect("the item parses");
    match fields(&input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors.into_iter().map(|error| error.to_string()).collect(),
    }
}

#[test]
fn each_shape_that_no_struct_of_values_can_have_is_refused_with_its_reason() {
    let cases = [
        (
            quote!(
                struct Values<T> {
                    label: Value<T>,
                }
            ),
            "a struct of values can't be generic",
        ),
        (
            quote!(
                struct Values(Value<String>);
            ),
            "`ValueFields` goes on a struct with named fields",
        ),
        (
            quote!(
                enum Values {
                    Label,
                }
            ),
            "`ValueFields` goes on a struct of the plugin's `Value<T>` and `LiveValue<T>` fields",
        ),
    ];
    for (item, expected) in cases {
        let messages = refusals(item.clone());
        assert!(
            matches!(&messages[..], [message] if message.starts_with(expected)),
            "{item}: {messages:?} isn't one message that starts with {expected:?}"
        );
    }
}

#[test]
fn each_field_is_a_value_keyed_by_its_name_raw_or_not() {
    let input: DeriveInput = syn::parse2(quote!(
        struct Values {
            /// The plugin's label.
            ///
            /// Rust's readers only.
            label: Value<String>,
            r#type: Value<u32>,
        }
    ))
    .expect("the item parses");
    let expanded = fields(&input).expect("the struct is taken").to_string();
    assert!(
        expanded.contains(r#""label" , "The plugin's label.""#),
        "{expanded}"
    );
    assert!(expanded.contains(r#""type" , """#), "{expanded}");
    assert!(!expanded.contains("Rust's readers"), "{expanded}");
    assert_eq!(expanded.matches("FieldValue > :: bind").count(), 2);
}
