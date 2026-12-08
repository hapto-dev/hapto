//! The doc comment of an item that a macro reads, as the page's TypeScript
//! shows it.

use syn::{Attribute, Expr, Lit, Meta};

/// Returns the first paragraph of the doc comment in `attrs`, each line as
/// rustdoc reads it: without the one space after `///`, and without the
/// indentation and the leading `*` of a `/** */` comment's lines. The rest,
/// such as an `# Errors` section, is written for Rust's readers.
pub(crate) fn first_paragraph(attrs: &[Attribute]) -> String {
    let lines: Vec<String> = attrs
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

#[cfg(test)]
mod tests {
    use super::doc_lines;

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
}
