//! `#[derive(ValueFields)]`: a struct of a plugin's `Value<T>` fields as the
//! values that its page shows and writes, each keyed by its field's name. It
//! writes `hapto_host::ValueFields` for the struct: a list with each field's
//! key, its doc comment and a function that writes its TypeScript, and a
//! `bind` that hands each field to an editor's binding.
//!
//! Rust removes a field whose `#[cfg]` is off before a derive runs, so this
//! derive can't refuse a field with `#[cfg]` as `#[commands]` refuses such a
//! command. The field is left out where its `#[cfg]` is off.

#[cfg(test)]
mod tests;

use proc_macro2::TokenStream as Tokens;
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Fields};

use crate::docs::first_paragraph;
use crate::own;

/// Writes `hapto_host::ValueFields` for `input`, or refuses what no struct of
/// values can be.
pub(crate) fn fields(input: &DeriveInput) -> Result<Tokens, Error> {
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            &input.generics,
            "a struct of values can't be generic, because the page's TypeScript names each \
             value's type",
        ));
    }
    let named = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => named,
            _ => {
                return Err(Error::new_spanned(
                    &input.ident,
                    "`ValueFields` goes on a struct with named fields, because each field's \
                     name is its value's key",
                ));
            }
        },
        _ => {
            return Err(Error::new_spanned(
                &input.ident,
                "`ValueFields` goes on a struct of the plugin's `Value<T>` fields",
            ));
        }
    };
    let to = own("to");
    let mut entries = Vec::new();
    let mut binds = Vec::new();
    for field in &named.named {
        let Some(name) = &field.ident else {
            continue;
        };
        let key = name.unraw().to_string();
        let docs = first_paragraph(&field.attrs);
        let ty = &field.ty;
        // Only the trait's path takes the field type's span, so an error about
        // the type points at the field. `self` keeps the macro's own span, as
        // the `&self` that `bind` declares does, so the two resolve together
        // when the struct comes from another macro.
        let field_value = quote_spanned! {ty.span()=> ::hapto_host::__private::FieldValue};
        entries.push(quote! {
            ::hapto_host::__private::Field::new(#key, #docs, <#ty as #field_value>::typescript)
        });
        binds.push(quote! {
            <#ty as #field_value>::bind(&self.#name, #key, #to);
        });
    }
    let ident = &input.ident;
    Ok(quote! {
        #[automatically_derived]
        impl ::hapto_host::ValueFields for #ident {
            const FIELDS: &'static [::hapto_host::__private::Field] = &[#(#entries),*];

            fn bind<B: ::hapto_host::__private::BindValue>(&self, #to: &mut B) {
                #(#binds)*
            }
        }
    })
}
