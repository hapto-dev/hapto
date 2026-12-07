//! A plugin's parameter map, the TypeScript module that types its page by
//! the plugin's declarations. It is written by hand rather than through
//! ts-rs, so it builds without the `typescript` feature, and the standalone
//! app writes it for `cargo hapto`.

use std::fmt::Write as _;

use hapto_params::{Kind, ParamSet};

/// Returns a plugin's parameter map, the `PARAMS` that the page passes to
/// `createHooks`, and its type: every parameter keyed by its stable key, in
/// declaration order, with what the page may show without asking. Ranges,
/// steps, defaults and snapping stay in Rust.
///
/// The module has no header, so the program that writes it to a file adds
/// one that says where the file comes from and how to write it again.
///
/// # Examples
///
/// ```
/// use hapto_bridge::param_map;
/// use hapto_params::{Kind, ParamDecl, ParamSetBuilder};
///
/// # fn main() -> Result<(), hapto_params::DeclError> {
/// let mut builder = ParamSetBuilder::new();
/// builder.add(ParamDecl::new("gain", "Gain", Kind::continuous(-24.0, 24.0, 0.1, None), 0.0)
///     .with_unit("dB"))?;
/// let set = builder.build();
///
/// let module = param_map(&set);
/// assert!(module.contains("export const PARAMS"));
/// assert!(module.contains("\"gain\": {"));
/// # Ok(())
/// # }
/// ```
pub fn param_map(set: &ParamSet) -> String {
    let mut out = String::from(
        "/** Every parameter, keyed by its stable key, in declaration order, the\n    \
         order hosts list it in. Hosts know it by a hash of its key. */\n\
         export const PARAMS = {\n",
    );
    for id in set.ids() {
        let decl = set.decl(id);
        let kind = match decl.kind {
            Kind::Continuous(_) => "continuous",
            Kind::Bool => "bool",
            Kind::Choice(_) => "choice",
        };
        let _ = writeln!(out, "  {}: {{", string(decl.key));
        let _ = writeln!(out, "    index: {},", id.index());
        let _ = writeln!(out, "    name: {},", string(decl.name));
        let _ = writeln!(out, "    unit: {},", string(decl.unit));
        let _ = writeln!(out, "    group: {},", string(decl.group));
        let _ = writeln!(out, "    kind: {},", string(kind));
        if let Kind::Choice(labels) = decl.kind {
            let labels: Vec<String> = labels.iter().map(|label| string(label)).collect();
            let _ = writeln!(out, "    labels: [{}],", labels.join(", "));
        }
        let _ = writeln!(out, "    bypass: {},", decl.bypass);
        out.push_str("  },\n");
    }
    out.push_str(
        "} as const;\n\n\
         /** The type of `PARAMS`, for `createHooks<Params, Events, Commands, Values>(client, PARAMS)`. */\n\
         export type Params = typeof PARAMS;\n",
    );
    out
}

/// Returns `text` as a TypeScript string literal, in JSON's escaping, which
/// TypeScript reads.
fn string(text: &str) -> String {
    serde_json::to_string(text).expect("a string always serialises")
}
