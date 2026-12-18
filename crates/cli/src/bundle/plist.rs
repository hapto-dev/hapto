//! A macOS bundle's `Info.plist`, written as Apple's XML property list.

use std::fmt::{self, Write as _};

/// A value of a property list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Value {
    String(String),
    Integer(u32),
    Bool(bool),
    Array(Vec<Value>),
    /// Keys and their values, in the order they are written.
    Dict(Vec<(&'static str, Value)>),
}

impl Value {
    /// Returns a string value.
    pub(super) fn string(text: impl Into<String>) -> Value {
        Value::String(text.into())
    }

    /// Writes the value into `out`, indented by `depth` tabs.
    fn write(&self, depth: usize, out: &mut String) -> fmt::Result {
        let tabs = "\t".repeat(depth);
        match self {
            Value::String(text) => writeln!(out, "{tabs}<string>{}</string>", escape_xml(text)),
            Value::Integer(number) => writeln!(out, "{tabs}<integer>{number}</integer>"),
            Value::Bool(true) => writeln!(out, "{tabs}<true/>"),
            Value::Bool(false) => writeln!(out, "{tabs}<false/>"),
            Value::Array(items) => {
                writeln!(out, "{tabs}<array>")?;
                for item in items {
                    item.write(depth + 1, out)?;
                }
                writeln!(out, "{tabs}</array>")
            }
            Value::Dict(entries) => {
                writeln!(out, "{tabs}<dict>")?;
                for (key, value) in entries {
                    writeln!(out, "{tabs}\t<key>{}</key>", escape_xml(key))?;
                    value.write(depth + 1, out)?;
                }
                writeln!(out, "{tabs}</dict>")
            }
        }
    }
}

/// Returns the property list whose root is `root`.
pub(super) fn document(root: &Value) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n",
    );
    // Writing to a `String` can't fail.
    let _ = root.write(0, &mut out);
    out.push_str("</plist>\n");
    out
}

/// Returns `text` with the characters that XML gives a meaning written as
/// entities.
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
