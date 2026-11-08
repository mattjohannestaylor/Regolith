//! Command dispatch: turn a [`Command`] into edits, then into a transaction or a string.

use regolith_markdown_text_buffer::{Change, Origin, Selection, Transaction};

use crate::contract::{Command, TransformContext, TransformError};
use crate::edit::{Outcome, apply_edits, map_offset, normalize};
use crate::{blocks, inline, table};

fn run(command: &Command, text: &str, sel: Selection, nl: &str) -> Result<Outcome, TransformError> {
    let sel = Selection {
        anchor: sel.anchor.min(text.len()),
        head: sel.head.min(text.len()),
    };
    Ok(match command {
        Command::Format(f) => inline::toggle_format(text, sel, *f),
        Command::Heading(level) => blocks::heading(text, sel, *level)?,
        Command::List(kind) => blocks::list(text, sel, *kind),
        Command::Quote => blocks::quote(text, sel),
        Command::Callout { callout_type } => blocks::callout(text, sel, callout_type, nl),
        Command::CodeBlock { language } => blocks::code_block(text, sel, language.as_deref(), nl),
        Command::InsertTable { rows, columns } => {
            blocks::insert_table(text, sel, *rows, *columns, nl)?
        }
        Command::HorizontalRule => blocks::horizontal_rule(text, sel, nl),
        Command::Footnote => blocks::footnote(text, sel, nl),
        Command::Math { block } => inline::math(text, sel, *block, nl),
        Command::Link => inline::link(text, sel, false),
        Command::Wikilink => inline::wikilink(text, sel),
        Command::Image => inline::link(text, sel, true),
        Command::Indent => blocks::indent(text, sel),
        Command::Outdent => blocks::outdent(text, sel),
        Command::ClearFormatting => inline::clear_formatting(text, sel),
        Command::ConvertToTable => table::convert(text, sel, nl)?,
        Command::Table(c) => table::command(text, sel, *c, nl)?,
    })
}

pub(crate) fn apply(
    command: &Command,
    ctx: &TransformContext<'_>,
) -> Result<Transaction, TransformError> {
    let text = ctx.text.text();
    let primary = ctx
        .selections
        .first()
        .copied()
        .unwrap_or_else(|| Selection::caret(0));
    let outcome = run(command, &text, primary, ctx.newline.as_str())?;
    Ok(to_transaction(outcome, ctx, &text, Origin::Command))
}

/// Turn an outcome into a transaction: map the non-primary selections through the edits.
pub(crate) fn to_transaction(
    outcome: Outcome,
    ctx: &TransformContext<'_>,
    text: &str,
    origin: Origin,
) -> Transaction {
    let edits = normalize(outcome.edits);
    let mut after = vec![outcome.selection];
    for other in ctx.selections.iter().skip(1) {
        let forward = other.anchor <= other.head;
        let r = other.range();
        let s = map_offset(&edits, r.start.min(text.len()), false);
        let e = map_offset(&edits, r.end.min(text.len()), true);
        after.push(if forward {
            Selection { anchor: s, head: e }
        } else {
            Selection { anchor: e, head: s }
        });
    }
    Transaction {
        changes: edits
            .into_iter()
            .map(|e| Change {
                range: e.range,
                insert: e.text,
            })
            .collect(),
        selection_before: ctx.selections.to_vec(),
        selection_after: after,
        origin,
    }
}

pub(crate) fn apply_to_str(
    command: &Command,
    text: &str,
    selection: Selection,
) -> Result<(String, Selection), TransformError> {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let outcome = run(command, text, selection, nl)?;
    let edits = normalize(outcome.edits);
    Ok((apply_edits(text, &edits), outcome.selection))
}
