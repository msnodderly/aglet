//! `link` and `unlink` commands.

use crate::*;

pub(crate) fn cmd_link(aglet: &Aglet<'_>, command: LinkCommand) -> CliResult {
    let (a, b, kind) = match &command {
        LinkCommand::DependsOn {
            item_id,
            depends_on_item_id,
        } => (item_id, depends_on_item_id, "depends-on"),
        LinkCommand::Blocks {
            blocker_item_id,
            blocked_item_id,
        } => (blocker_item_id, blocked_item_id, "blocks"),
        LinkCommand::Related {
            item_a_id,
            item_b_id,
        } => (item_a_id, item_b_id, "related"),
    };
    let a = resolve_item_id(a, aglet.store())?;
    let b = resolve_item_id(b, aglet.store())?;
    let result = match command {
        LinkCommand::DependsOn { .. } => aglet.link_items_depends_on(a, b)?,
        LinkCommand::Blocks { .. } => aglet.link_items_blocks(a, b)?,
        LinkCommand::Related { .. } => aglet.link_items_related(a, b)?,
    };
    let outcome = if result.created {
        "linked"
    } else {
        "link already exists:"
    };
    println!("{outcome} {a} {kind} {b}");
    Ok(())
}

pub(crate) fn cmd_unlink(aglet: &Aglet<'_>, command: UnlinkCommand) -> CliResult {
    let (a, b, kind) = match &command {
        UnlinkCommand::Blocks {
            blocker_item_id,
            blocked_item_id,
        } => (blocker_item_id, blocked_item_id, "blocks"),
        UnlinkCommand::DependsOn {
            item_id,
            depends_on_item_id,
        } => (item_id, depends_on_item_id, "depends-on"),
        UnlinkCommand::Related {
            item_a_id,
            item_b_id,
        } => (item_a_id, item_b_id, "related"),
    };
    let a = resolve_item_id(a, aglet.store())?;
    let b = resolve_item_id(b, aglet.store())?;
    match command {
        UnlinkCommand::Blocks { .. } => aglet.unlink_items_blocks(a, b)?,
        UnlinkCommand::DependsOn { .. } => aglet.unlink_items_depends_on(a, b)?,
        UnlinkCommand::Related { .. } => aglet.unlink_items_related(a, b)?,
    }
    println!("unlinked {a} {kind} {b}");
    Ok(())
}

/// The prereqs / dependents / related sections shown by `show` and
/// `export --include-links`, each sorted by linked item text.
pub(crate) fn item_link_section_lines(store: &Store, item_id: ItemId) -> CliResult<Vec<String>> {
    let sections = [
        ("prereqs", store.list_dependency_ids_for_item(item_id)?),
        (
            "dependents (blocks)",
            store.list_dependent_ids_for_item(item_id)?,
        ),
        ("related", store.list_related_ids_for_item(item_id)?),
    ];
    let mut lines = Vec::new();
    for (label, ids) in sections {
        let mut rows: Vec<(String, String)> = ids
            .into_iter()
            .map(|id| match store.get_item(id) {
                Ok(item) => (
                    item.text.to_ascii_lowercase(),
                    format!("  {id} | {} | {}", item.status_label(), item.text),
                ),
                Err(_) => (
                    id.to_string(),
                    format!("  {id} | missing | (linked item unavailable)"),
                ),
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let none = if rows.is_empty() { " (none)" } else { "" };
        lines.push(format!("{label}:{none}"));
        lines.extend(rows.into_iter().map(|(_, line)| line));
    }
    Ok(lines)
}
