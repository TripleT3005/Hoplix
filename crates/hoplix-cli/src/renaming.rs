use hoplix_core::{
    FolderNames, RenameRules, RenameSource, RowStatus, Timestamp, apply_step, current_names,
    folder_name, plan_renames,
};
use hoplix_core::{SortKey, SortOrder, is_safe_name, shown_name, sort_entries};

use crate::arguments::Options;
use crate::{Opened, describe};

// Renaming

pub(crate) async fn rename_entries(
    opened: &Opened,
    pattern: String,
    options: &Options,
) -> Result<(), String> {
    let file_system = opened.file_system.as_ref();
    let mut entries = file_system.list(&opened.path).await.map_err(describe)?;
    entries.retain(|entry| is_safe_name(&entry.name));
    sort_entries(&mut entries, SortKey::Name, SortOrder::Ascending);
    let sources: Vec<RenameSource> = entries
        .iter()
        .map(|entry| RenameSource {
            name: entry.name.clone(),
            is_directory: entry.is_directory(),
            modified: entry.modified.map(Timestamp::utc),
        })
        .collect();
    let rules = RenameRules {
        pattern,
        find: options.find.clone().unwrap_or_default(),
        replace: options.replace.clone().unwrap_or_default(),
        ..RenameRules::default()
    };
    let parent = folder_name(file_system, &opened.path);
    let case_insensitive = !file_system.is_remote() && cfg!(any(windows, target_os = "macos"));
    let plan = plan_renames(&rules, &sources, &parent, &[], case_insensitive, &|name| {
        file_system.check_name(name).is_ok()
    });
    for row in plan
        .rows
        .iter()
        .filter(|row| row.status != RowStatus::Unchanged)
    {
        match rename_problem(row.status) {
            Some(problem) => println!(
                "{} -> {} ({problem})",
                shown_name(&row.old),
                shown_name(&row.new)
            ),
            None => println!("{} -> {}", shown_name(&row.old), shown_name(&row.new)),
        }
    }
    let problems = plan.rows.iter().filter(|row| row.status.is_error()).count();
    if problems > 0 {
        return Err(format!(
            "{problems} name(s) have a problem, nothing was renamed"
        ));
    }
    if options.dry_run || plan.changes() == 0 {
        println!(
            "{} of {} name(s) would change{}",
            plan.changes(),
            plan.rows.len(),
            if options.dry_run {
                ", nothing renamed (dry run)"
            } else {
                ""
            }
        );
        return Ok(());
    }
    let steps = plan.steps();
    let names = FolderNames::default();
    for (index, step) in steps.iter().enumerate() {
        if let Err(error) = apply_step(file_system, &opened.path, step, &names).await {
            let done = current_names(&plan.rows, &steps[..index]);
            let mut message = format!(
                "renaming {} failed: {}",
                shown_name(&step.from),
                describe(error)
            );
            if done.is_empty() {
                message.push_str("; nothing was renamed");
            } else {
                message.push_str("; already renamed:");
                for (old, current) in done {
                    message.push_str(&format!(
                        "
  {} -> {}",
                        shown_name(&old),
                        shown_name(&current)
                    ));
                }
            }
            return Err(message);
        }
    }
    println!("{} renamed", plan.changes());
    Ok(())
}

fn rename_problem(status: RowStatus) -> Option<&'static str> {
    match status {
        RowStatus::Unchanged | RowStatus::Ready => None,
        RowStatus::Duplicate => Some("conflict: same new name"),
        RowStatus::Exists => Some("conflict: name exists"),
        RowStatus::InvalidName => Some("invalid name"),
        RowStatus::MissingDate => Some("invalid: no date"),
    }
}
