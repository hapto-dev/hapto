//! What `#[commands]` refuses, by its message, and what it keeps of a
//! refused block, and the doc lines it reads.

use proc_macro2::TokenStream as Tokens;
use quote::quote;

use super::{doc_lines, expand};

/// Expands `#[commands]` with `attr` on `item`, and returns the messages of
/// its errors, which the expansion holds as `compile_error!` calls.
fn refusals(attr: Tokens, item: Tokens) -> Vec<String> {
    let expanded = expand(attr, item);
    let file: syn::File = syn::parse2(expanded).expect("the expansion parses");
    file.items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Macro(call)
                if call
                    .mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|last| last.ident == "compile_error") =>
            {
                let text: syn::LitStr = call.mac.parse_body().expect("a message");
                Some(text.value())
            }
            _ => None,
        })
        .collect()
}

/// The one message that `#[commands]` gives for a block holding `function`.
fn refusal(function: Tokens) -> String {
    let messages = refusals(quote!(), quote!(impl Panel { #function }));
    match &messages[..] {
        [message] => message.clone(),
        _ => panic!("one refusal for {function}, got {messages:?}"),
    }
}

/// Checks that each function in `cases` is refused with a message that
/// starts with its text.
fn assert_refused(cases: &[(Tokens, &str)]) {
    for (function, expected) in cases {
        let message = refusal(function.clone());
        assert!(
            message.starts_with(expected),
            "{function}: {message:?} doesn't start with {expected:?}"
        );
    }
}

#[test]
fn each_signature_that_no_command_can_have_is_refused_with_its_reason() {
    assert_refused(&[
        (
            quote!(
                fn echo<T: Clone>(&self, value: T) -> T {
                    value
                }
            ),
            "a command can't be generic",
        ),
        (
            quote!(
                fn name<'a>(&'a self) -> &'a str {
                    ""
                }
            ),
            "a command takes no lifetime parameters",
        ),
        (
            quote!(
                async fn version(&self) -> u32 {
                    1
                }
            ),
            "an async command takes `plugin: PluginHandle<Self>` in place of `self`",
        ),
        (
            quote!(
                unsafe fn version(&self) -> u32 {
                    1
                }
            ),
            "a command can't be `unsafe`",
        ),
        (
            quote!(
                extern "C" fn version() -> u32 {
                    1
                }
            ),
            "a command can't be `extern`",
        ),
        (
            quote!(
                fn version(self) -> u32 {
                    1
                }
            ),
            "a command takes `&self`, `&mut self` or no receiver",
        ),
        (
            quote!(
                fn version(self: Box<Self>) -> u32 {
                    1
                }
            ),
            "a command takes `&self`, `&mut self` or no receiver",
        ),
    ]);
}

#[test]
fn each_parameter_result_or_item_that_no_command_can_have_is_refused_with_its_reason() {
    assert_refused(&[
        (
            quote!(
                fn greet(&self, name: &str) -> String {
                    name.into()
                }
            ),
            "a command's parameter is owned",
        ),
        (
            quote!(
                fn add(&self, (a, b): (u32, u32)) -> u32 {
                    a + b
                }
            ),
            "a command's parameter is a name",
        ),
        (
            quote!(
                fn keep(&self, ref name: String) {}
            ),
            "a command's parameter is a plain name",
        ),
        (
            quote!(
                fn keep(&self, name: impl Into<String>) {}
            ),
            "a command's parameter has a type, not `impl Trait`",
        ),
        (
            quote!(
                fn version(&self) -> impl Clone {
                    1
                }
            ),
            "a command returns a type, not `impl Trait`",
        ),
        (
            quote!(
                #[cfg(windows)]
                fn reveal(&self) {}
            ),
            "a command can't be compiled only on some systems",
        ),
        (
            quote!(
                #[cfg_attr(windows, allow(dead_code), cfg(feature = "reveal"))]
                fn reveal(&self) {}
            ),
            "a command can't be compiled only on some systems",
        ),
        (
            quote!(
                #[cfg_attr(windows, cfg_attr(test, cfg(feature = "reveal")))]
                fn reveal(&self) {}
            ),
            "a command can't be compiled only on some systems",
        ),
        (
            quote!(
                const VERSION: u32 = 1;
            ),
            "a `#[commands]` block holds only functions",
        ),
    ]);
}

#[test]
fn an_attribute_that_a_condition_adds_to_a_command_is_no_refusal() {
    let kept = refusals(
        quote!(),
        quote!(
            impl Panel {
                #[cfg_attr(feature = "trace", tracing::instrument)]
                #[cfg_attr(test, allow(dead_code), must_use)]
                fn version(&self) -> u32 {
                    1
                }
            }
        ),
    );
    assert_eq!(kept, [] as [String; 0]);
}

#[test]
fn the_attribute_takes_no_arguments_and_goes_on_the_plugins_own_block() {
    assert_eq!(
        refusals(quote!(rename), quote!(impl Panel {})),
        ["`commands` takes no arguments"]
    );
    let trait_block = refusals(quote!(), quote!(impl Clone for Panel {}));
    assert_eq!(
        trait_block,
        ["`commands` goes on the plugin's own impl block, not on a trait's impl"]
    );
    let function = refusals(
        quote!(),
        quote!(
            fn version() -> u32 {
                1
            }
        ),
    );
    assert_eq!(function.len(), 1);
    assert!(
        function[0].starts_with("`commands` goes on the plugin's impl block, not on a function"),
        "{function:?}"
    );
}

#[test]
fn a_refused_block_is_kept_as_written_with_no_commands_and_no_check() {
    let expanded = expand(
        quote!(),
        quote!(impl Panel {
            fn version(&self) -> u32 { 1 }
            async fn load(&self) {}
        }),
    );
    let file: syn::File = syn::parse2(expanded).expect("the expansion parses");
    let text = quote!(#file).to_string();
    assert!(
        text.contains("fn version"),
        "the block stays, so calls of its functions still compile"
    );
    assert!(
        text.contains("CommandMethods"),
        "an empty list, so `Commands::methods()` still compiles"
    );
    assert!(
        !text.contains("named"),
        "no check, which would fail as well"
    );
    assert!(!text.contains("Command :: new"), "{text}");
}

#[test]
fn an_async_command_runs_later_and_a_plain_one_now() {
    let block = quote!(impl Panel {
        fn version(&self) -> u32 { 1 }
        async fn load(plugin: PluginHandle<Self>, path: String) -> Result<u32, String> {
            Ok(1)
        }
    });
    assert_eq!(refusals(quote!(), block.clone()), Vec::<String>::new());
    let expanded = expand(quote!(), block).to_string();
    assert_eq!(expanded.matches("Run :: Now").count(), 1, "{expanded}");
    assert_eq!(expanded.matches("Run :: Later").count(), 1, "{expanded}");
}

#[test]
fn a_block_that_compiles_is_checked_unless_it_is_generic() {
    let plain = expand(
        quote!(),
        quote!(impl Panel { fn version(&self) -> u32 { 1 } }),
    );
    assert!(plain.to_string().contains("named"), "{plain}");
    let generic = expand(
        quote!(),
        quote!(
            impl<T: 'static> Panel<T> {
                fn version(&self) -> u32 {
                    1
                }
            }
        ),
    );
    assert!(!generic.to_string().contains("named"), "{generic}");
}

#[test]
fn a_doc_line_loses_its_one_space_and_a_block_comment_its_stars() {
    assert_eq!(doc_lines(" Loads a sample."), ["Loads a sample."]);
    assert_eq!(doc_lines("  Indented."), [" Indented."]);
    assert_eq!(
        doc_lines("\n     * Loads a sample.\n     *\n     * More.\n     "),
        ["", "Loads a sample.", "", "More.", ""]
    );
    assert_eq!(
        doc_lines("\n     Loads a sample.\n\n     More.\n     "),
        ["", "Loads a sample.", "", "More.", ""]
    );
}
