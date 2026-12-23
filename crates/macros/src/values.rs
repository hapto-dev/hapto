//! `#[derive(ValueFields)]`: a struct of a plugin's `Value<T>` and
//! `LiveValue<T>` fields as the values of its page, each keyed by its field's
//! name. It writes `hapto_host::ValueFields` for the struct: a list with each
//! field's key, its doc comment and its type, and a `bind` that hands each
//! field to an editor's binding. It also writes the `make` behind
//! `ValueFields::new`, which makes each field at its default, and a constant
//! for each field that fails the build when the field's value is too large.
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
                "`ValueFields` goes on a struct of the plugin's `Value<T>` and `LiveValue<T>` \
                 fields",
            ));
        }
    };
    let (to, set) = (own("to"), own("set"));
    let mut entries = Vec::new();
    let mut binds = Vec::new();
    let mut made = Vec::new();
    let mut bounds = Vec::new();
    let mut fits = Vec::new();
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
            ::hapto_host::__private::Field::of::<#ty>(#key, #docs)
        });
        binds.push(quote! {
            <#ty as #field_value>::bind(&self.#name, #key, #to);
        });
        fits.push(quote_spanned! {ty.span()=> let () = <#ty as #field_value>::FITS; });
        let make_field = quote! {::hapto_host::__private::MakeField<HaptoParamSet>};
        made.push(quote! { #name: <#ty as #make_field>::make(#set) });
        bounds.push(quote! { #ty: #make_field });
    }
    let ident = &input.ident;
    // A type parameter hides a type of the plugin's that has its name, so each
    // has a name that no plugin's type has.
    //
    // `cargo check` evaluates a free constant, and not an impl's. The checks
    // are in the impl's, because a field's type may name `Self`.
    Ok(quote! {
        const _: () = <#ident as ::hapto_host::ValueFields>::FITS;

        #[automatically_derived]
        impl ::hapto_host::ValueFields for #ident {
            const FIELDS: &'static [::hapto_host::__private::Field] = &[#(#entries),*];
            const FITS: () = { #(#fits)* };

            fn bind<HaptoBindValue>(&self, #to: &mut HaptoBindValue)
            where
                HaptoBindValue: ::hapto_host::__private::BindValue,
            {
                #(#binds)*
            }
        }

        #[automatically_derived]
        impl<HaptoParamSet> ::hapto_host::__private::MakeFields<HaptoParamSet> for #ident
        where
            #(#bounds),*
        {
            fn make(#set: &HaptoParamSet) -> Self {
                Self { #(#made),* }
            }
        }
    })
}
