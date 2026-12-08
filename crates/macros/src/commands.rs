//! `#[commands]`: the functions of a plugin's impl block as its commands. It
//! keeps the block as it is and writes `hapto_host::CommandMethods` for its
//! type, whose list holds, for each command, its name, its doc comment, how
//! it runs, and a function that writes its TypeScript. A plain command's run
//! decodes the page's arguments, runs it and encodes its result, and an async
//! one's decodes the arguments and returns a future that runs it and encodes
//! its result. Each parameter's type picks where its value comes from, the
//! page's arguments or Hapto, through the kinds in `hapto_host::__private`.
//! For a block that isn't generic the macro also writes a check, run while
//! compiling, that the plugin's `Plugin::COMMANDS` names the block.
//!
//! A refusal leaves the block, or the function, as it was written, with the
//! errors beside it, so the compiler reports only the refusal and not the
//! errors of code that calls a command.

#[cfg(test)]
mod tests;

use proc_macro2::{Span, TokenStream as Tokens};
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Error, Expr, FnArg, GenericParam, Ident, ImplItem, ImplItemFn, ItemFn, ItemImpl, Lit, Meta,
    Pat, ReturnType, Signature, Token, Type,
};

use crate::combine;

/// Expands `#[commands]` with the arguments `attr` on the item `item`.
pub(crate) fn expand(attr: Tokens, item: Tokens) -> Tokens {
    let block: ItemImpl = match syn::parse2(item.clone()) {
        Ok(block) => block,
        Err(error) => {
            let error = match syn::parse2::<ItemFn>(item.clone()) {
                Ok(function) => Error::new_spanned(
                    function.sig.ident,
                    "`commands` goes on the plugin's impl block, not on a function. A function \
                     outside the block becomes a command through a function in the block that \
                     calls it",
                ),
                Err(_) => error,
            };
            let error = error.to_compile_error();
            return quote!(#item #error);
        }
    };
    if let Some((_, path, _)) = &block.trait_ {
        let error = Error::new_spanned(
            path,
            "`commands` goes on the plugin's own impl block, not on a trait's impl",
        )
        .to_compile_error();
        return quote!(#block #error);
    }
    let mut errors: Option<Error> = None;
    if !attr.is_empty() {
        combine(
            &mut errors,
            Error::new_spanned(attr, "`commands` takes no arguments"),
        );
    }
    let mut commands = Vec::new();
    for item in &block.items {
        let command = match item {
            ImplItem::Fn(function) => Command::read(function).map(|command| command.write()),
            other => Err(Error::new_spanned(
                other,
                "a `#[commands]` block holds only functions, each a command, so put other items \
                 in another impl block",
            )),
        };
        match command {
            Ok(command) => commands.push(command),
            Err(error) => combine(&mut errors, error),
        }
    }
    let self_ty = &block.self_ty;
    let (impl_generics, _, where_clause) = block.generics.split_for_impl();
    // The `use` brings in the kinds through which method lookup picks each
    // parameter's source and each result's encoding, for every command of
    // the list.
    let methods = |list: &[Tokens]| {
        quote! {
            impl #impl_generics ::hapto_host::CommandMethods for #self_ty #where_clause {
                const LIST: &'static [::hapto_host::__private::Command<Self>] = {
                    #[allow(unused_imports)]
                    use ::hapto_host::__private::{
                        ChannelKind as _, HandleKind as _, JsonKind as _, ResultKind as _,
                        ValueKind as _,
                    };
                    &[#(#list),*]
                };
            }
        }
    };
    if let Some(errors) = errors {
        // An empty list, so the plugin's `Commands::methods()` still compiles,
        // and no check of it, which would fail for want of the commands.
        let methods = methods(&[]);
        let errors = errors.to_compile_error();
        return quote!(#block #methods #errors);
    }
    let methods = methods(&commands);
    // A generic block's type has no one `Plugin` impl to check.
    let check = block.generics.params.is_empty().then(|| {
        quote_spanned! {self_ty.span()=>
            const _: () = ::std::assert!(
                ::hapto_host::__private::named::<#self_ty>(),
                "the plugin's `impl Plugin` doesn't name its `#[hapto_host::commands]` block, \
                 so add `const COMMANDS: Commands<Self> = Commands::methods();` to it",
            );
        }
    });
    quote!(#block #methods #check)
}

/// One parameter of a command: its name, its type, and whether it is an
/// `Option`, which the page may leave out.
struct Param<'a> {
    name: &'a Ident,
    ty: &'a Type,
    optional: bool,
}

/// One command, as the macro reads it from a function's signature.
struct Command<'a> {
    name: &'a Ident,
    docs: String,
    shape: Shape,
    params: Vec<Param<'a>>,
    /// The type of its result.
    output: Tokens,
}

/// How a command runs, which its signature says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// A plain method, which takes `&self` or `&mut self` and returns at once.
    Method,
    /// A plain associated function, which takes no `self` and returns at
    /// once.
    Function,
    /// An `async fn`, which takes no `self` and runs on the runtime.
    Async,
}

impl Shape {
    /// Reads the shape of the command whose signature is `sig`.
    fn read(sig: &Signature) -> Result<Shape, Error> {
        let Some(receiver) = sig.receiver() else {
            return Ok(if sig.asyncness.is_some() {
                Shape::Async
            } else {
                Shape::Function
            });
        };
        if receiver.reference.is_none() || receiver.colon_token.is_some() {
            return Err(Error::new_spanned(
                receiver,
                "a command takes `&self`, `&mut self` or no receiver",
            ));
        }
        if sig.asyncness.is_some() {
            return Err(Error::new_spanned(
                receiver,
                "an async command takes `plugin: PluginHandle<Self>` in place of `self`, \
                 because the plugin is free while the command waits, and \
                 `plugin.with(|this| ...)` runs code with it at its next tick",
            ));
        }
        Ok(Shape::Method)
    }
}

impl<'a> Command<'a> {
    /// Reads `function`, a function of the block.
    fn read(function: &'a ImplItemFn) -> Result<Command<'a>, Error> {
        if let Some(attr) = function.attrs.iter().find(|attr| adds_cfg(&attr.meta)) {
            return Err(Error::new_spanned(
                attr,
                "a command can't be compiled only on some systems, because the page's types \
                 would then differ between them, so keep one command and have it call a \
                 function that has a version for each system",
            ));
        }
        let sig = &function.sig;
        refuse_shape(sig)?;
        let shape = Shape::read(sig)?;
        let params = sig
            .inputs
            .iter()
            .filter_map(|input| match input {
                FnArg::Typed(param) => Some(Param::read(param)),
                FnArg::Receiver(_) => None,
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Command {
            name: &sig.ident,
            docs: docs(function),
            shape,
            params,
            output: output(&sig.output)?,
        })
    }

    /// Writes its entry in the list: a `Command::new` call.
    fn write(&self) -> Tokens {
        let name = self.name;
        let text = name.unraw().to_string();
        let docs = &self.docs;
        let run = if self.shape == Shape::Async {
            self.later(&text)
        } else {
            self.now(&text)
        };
        let signature = self.signature();
        quote_spanned! {name.span()=>
            ::hapto_host::__private::Command::new(#text, #docs, #run, #signature)
        }
    }

    /// Writes a plain command's run: a closure that decodes the arguments,
    /// runs the command on the plugin and encodes its result.
    fn now(&self, text: &str) -> Tokens {
        let (plugin, args, cx, returned) = (own("plugin"), own("args"), own("cx"), own("returned"));
        let decode = self.decode(text);
        let call = self.call();
        let encode = self.encode(text);
        quote! {
            ::hapto_host::__private::Run::Now(
                |#plugin: &mut Self,
                 #args: ::hapto_host::__private::Json,
                 #cx: &mut ::hapto_host::__private::Context<Self>|
                 -> ::std::result::Result<::hapto_host::__private::Json, ::std::string::String> {
                    #decode
                    let #returned = #call;
                    #encode
                },
            )
        }
    }

    /// Writes an async command's run: a closure that decodes the arguments
    /// and returns the future that runs the command and encodes its result.
    fn later(&self, text: &str) -> Tokens {
        let (args, cx, returned) = (own("args"), own("cx"), own("returned"));
        let decode = self.decode(text);
        let call = self.call();
        let encode = self.encode(text);
        // Spanned to the command, so an error that its future isn't `Send`
        // points at it.
        let task = quote_spanned! {self.name.span()=>
            ::std::boxed::Box::pin(async move {
                let #returned = #call.await;
                #encode
            })
        };
        quote! {
            ::hapto_host::__private::Run::Later(
                |#args: ::hapto_host::__private::Json,
                 #cx: &mut ::hapto_host::__private::Context<Self>|
                 -> ::std::result::Result<::hapto_host::__private::Task, ::std::string::String> {
                    #decode
                    ::std::result::Result::Ok(#task)
                },
            )
        }
    }

    /// Writes the decoding of the call's arguments into the command's
    /// parameters, each through the kind that its type picks.
    fn decode(&self, text: &str) -> Tokens {
        let (args, cx) = (own("args"), own("cx"));
        let takes = self.params.iter().map(|Param { name, ty, .. }| {
            let key = name.unraw().to_string();
            let take = quote_spanned! {ty.span()=>
                (&::std::marker::PhantomData::<#ty>)
                    .param_kind()
                    .take(&mut #args, #cx, #key)?
            };
            quote!(let #name: #ty = #take;)
        });
        quote! {
            let mut #args = ::hapto_host::__private::Args::new(#text, #args)?;
            #(#takes)*
            #args.finish()?;
        }
    }

    /// Writes the command's call, `Self::name(...)`, with the plugin first
    /// for a method.
    fn call(&self) -> Tokens {
        let name = self.name;
        let names = self.params.iter().map(|param| param.name);
        if self.shape == Shape::Method {
            let plugin = own("plugin");
            quote!(Self::#name(#plugin, #(#names),*))
        } else {
            quote!(Self::#name(#(#names),*))
        }
    }

    /// Writes the encoding of the command's result.
    fn encode(&self, text: &str) -> Tokens {
        let output = &self.output;
        let returned = own("returned");
        quote_spanned! {output.span()=>
            (&::std::marker::PhantomData::<#output>).output_kind().encode(#text, #returned)
        }
    }

    /// Writes the signature: a closure that returns the command's arguments
    /// and result as TypeScript. A parameter that Hapto passes in has none.
    fn signature(&self) -> Tokens {
        let (types, marker, returns) = (own("types"), own("marker"), own("returns"));
        let fields = self.params.iter().map(|param| {
            let key = format!(
                "{}{}",
                param.name.unraw(),
                if param.optional { "?" } else { "" }
            );
            let ty = param.ty;
            quote! {
                (&::std::marker::PhantomData::<#ty>)
                    .param_kind()
                    .typescript(::std::marker::PhantomData::<#ty>, #types)
                    .map(|written| ::std::format!("{}: {}", #key, written))
            }
        });
        let output = &self.output;
        quote! {
            |#types: &mut ::hapto_host::__private::TypeScript| -> ::std::string::String {
                let #marker = ::std::marker::PhantomData::<#output>;
                let #returns = (&#marker).output_kind().returns(#marker, #types);
                ::hapto_host::__private::signature(::std::vec![#(#fields),*], &#returns)
            }
        }
    }
}

/// Returns the identifier `name`, the macro's own, which no name of the
/// plugin's can clash with.
fn own(name: &str) -> Ident {
    Ident::new(name, Span::mixed_site())
}

impl<'a> Param<'a> {
    /// Reads `param`, one of a command's parameters.
    fn read(param: &'a syn::PatType) -> Result<Param<'a>, Error> {
        let Pat::Ident(ident) = &*param.pat else {
            return Err(Error::new_spanned(
                &param.pat,
                "a command's parameter is a name, which the page's arguments are keyed by",
            ));
        };
        if ident.by_ref.is_some() || ident.subpat.is_some() {
            return Err(Error::new_spanned(
                ident,
                "a command's parameter is a plain name",
            ));
        }
        let ty = &*param.ty;
        match ty {
            Type::Reference(_) => Err(Error::new_spanned(
                ty,
                "a command's parameter is owned, because Hapto decodes it from the page's JSON \
                 or passes it in, so take a `String` in place of a `&str`, a `Vec<T>` in place \
                 of a `&[T]`, and a `PluginHandle<Self>` or a `Channel<T>` itself",
            )),
            Type::ImplTrait(_) => Err(Error::new_spanned(
                ty,
                "a command's parameter has a type, not `impl Trait`",
            )),
            _ => Ok(Param {
                name: &ident.ident,
                ty,
                optional: is_option(ty),
            }),
        }
    }
}

/// Whether `ty` is written as an `Option`, which the page may leave out.
fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Path(path)
        if path.qself.is_none()
            && path.path.segments.last().is_some_and(|last| last.ident == "Option"))
}

/// Whether the attribute `meta` can leave its function out of a build: a
/// `cfg`, or a `cfg_attr` that adds one. A `cfg_attr` that adds any other
/// attribute keeps the function on every system. One that can't be read
/// counts, so that it is refused as before.
fn adds_cfg(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") {
        return true;
    }
    if !meta.path().is_ident("cfg_attr") {
        return false;
    }
    let Meta::List(list) = meta else {
        return true;
    };
    // The condition comes first, and then the attributes that it adds.
    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .map_or(true, |parts| parts.iter().skip(1).any(adds_cfg))
}

/// Refuses what no command can be: generic, `unsafe`, `extern` or variadic.
fn refuse_shape(sig: &Signature) -> Result<(), Error> {
    let generics = &sig.generics.params;
    let refused = if generics
        .iter()
        .any(|param| !matches!(param, GenericParam::Lifetime(_)))
    {
        Some((
            generics.span(),
            "a command can't be generic, because the page's TypeScript names each of its types",
        ))
    } else if !generics.is_empty() {
        Some((
            generics.span(),
            "a command takes no lifetime parameters, so leave them out, as in \
             `fn name(&self) -> &str`",
        ))
    } else if let Some(token) = &sig.unsafety {
        Some((token.span(), "a command can't be `unsafe`"))
    } else if let Some(abi) = &sig.abi {
        Some((abi.span(), "a command can't be `extern`"))
    } else {
        sig.variadic
            .as_ref()
            .map(|variadic| (variadic.span(), "a command can't be variadic"))
    };
    match refused {
        Some((span, message)) => Err(Error::new(span, message)),
        None => Ok(()),
    }
}

/// Returns the type of a command's result: `()` when it names none.
fn output(output: &ReturnType) -> Result<Tokens, Error> {
    let ty = match output {
        ReturnType::Default => return Ok(quote!(())),
        ReturnType::Type(_, ty) => &**ty,
    };
    if let Type::ImplTrait(_) = ty {
        return Err(Error::new_spanned(
            ty,
            "a command returns a type, not `impl Trait`, so that its TypeScript can be written",
        ));
    }
    Ok(quote!(#ty))
}

/// Returns the first paragraph of `function`'s doc comment, each line as
/// rustdoc reads it: without the one space after `///`, and without the
/// indentation and the leading `*` of a `/** */` comment's lines. The rest,
/// such as an `# Errors` section, is written for Rust's readers.
fn docs(function: &ImplItemFn) -> String {
    let lines: Vec<String> = function
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            Meta::NameValue(pair) => match &pair.value {
                Expr::Lit(literal) => match &literal.lit {
                    Lit::Str(text) => Some(text.value()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .flat_map(|text| doc_lines(&text))
        .collect();
    lines
        .iter()
        .skip_while(|line| line.is_empty())
        .take_while(|line| !line.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Returns the lines of one doc attribute's `text`. A `///` line gives one
/// line, without its one leading space. A `/** */` comment gives several,
/// each without its indentation, and without its leading `*` when every line
/// that holds text has one.
fn doc_lines(text: &str) -> Vec<String> {
    if !text.contains('\n') {
        return vec![text.strip_prefix(' ').unwrap_or(text).trim_end().to_owned()];
    }
    let starred = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .all(|line| line.starts_with('*'));
    text.lines()
        .map(|line| {
            let line = line.trim();
            let line = match line.strip_prefix('*') {
                Some(rest) if starred => rest.strip_prefix(' ').unwrap_or(rest),
                _ => line,
            };
            line.to_owned()
        })
        .collect()
}
