use std::sync::Arc;
use std::time::UNIX_EPOCH;

use hoplix_core::{
    Entry, PermissionChange, Search, SortKey, SortOrder, is_safe_name, mode_text, permission_text,
    remove_recursive, set_permissions_with, shown_child, shown_name, sort_entries,
};

use crate::arguments::Options;
use crate::connection::{open, resolve};
use crate::describe;
use crate::sync::warn_skipped;
use crate::target::Target;

// Listing

pub(crate) async fn list(target: &Target, options: &Options) -> Result<(), String> {
    let opened = open(target, options).await?;
    let mut entries = opened
        .file_system
        .list(&opened.path)
        .await
        .map_err(describe)?;
    sort_entries(&mut entries, SortKey::Name, SortOrder::Ascending);
    let file_system = opened.file_system.as_ref();
    entries.retain(|entry| {
        let safe = is_safe_name(&entry.name);
        if !safe {
            warn_skipped(&shown_child(file_system, &opened.path, &entry.name));
        }
        safe
    });
    for entry in &entries {
        println!("{}", list_line(entry));
    }
    opened.file_system.close().await;
    Ok(())
}

pub(crate) fn list_line(entry: &Entry) -> String {
    let kind = match (entry.is_directory(), entry.is_link) {
        (true, false) => "d",
        (true, true) => "D",
        (false, false) => "-",
        (false, true) => "l",
    };
    let size = entry.size.map(|size| size.to_string()).unwrap_or_default();
    format!("{kind} {size:>14}  {}", shown_name(&entry.name))
}

pub(crate) async fn show_properties(target: &Target, options: &Options) -> Result<(), String> {
    let opened = open(target, options).await?;
    let properties = opened
        .file_system
        .properties(&opened.path)
        .await
        .map_err(describe)?;
    let entry = &properties.entry;
    println!("path: {}", shown_name(&opened.path));
    println!(
        "type: {}",
        if entry.is_directory() {
            "directory"
        } else {
            "file"
        }
    );
    println!("link: {}", if entry.is_link { "yes" } else { "no" });
    if let Some(size) = entry.size {
        println!("size: {size}");
    }
    if let Some(seconds) = entry
        .modified
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
    {
        println!("modified: {} (Unix time)", seconds.as_secs());
    }
    if let Some(mode) = properties.permissions {
        println!(
            "permissions: {} ({})",
            mode_text(mode),
            permission_text(mode)
        );
    }
    if let Some(owner) = &properties.owner {
        println!("owner: {}", shown_name(owner));
    }
    if let Some(group) = &properties.group {
        println!("group: {}", shown_name(group));
    }
    if let Some(attributes) = properties.attributes {
        let flag = |value: bool| if value { "yes" } else { "no" };
        println!("read-only: {}", flag(attributes.read_only));
        println!("hidden: {}", flag(attributes.hidden));
    }
    opened.file_system.close().await;
    Ok(())
}

// Changes

pub(crate) async fn change_permissions(
    target: &Target,
    mode: u32,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let opened = open(target, options).await?;
    let change = PermissionChange {
        mode,
        recursive,
        files: true,
        folders: true,
    };
    let result = set_permissions_with(Arc::clone(&opened.file_system), &opened.path, change).await;
    opened.file_system.close().await;
    let changed = result.map_err(describe)?;
    if recursive {
        println!("{changed} changed");
    }
    Ok(())
}

pub(crate) async fn find(target: &Target, pattern: &str, options: &Options) -> Result<(), String> {
    let opened = open(target, options).await?;
    let mut search = Search::new(
        Arc::clone(&opened.file_system),
        &opened.path,
        pattern,
        options.depth,
    );
    let mut unreadable = 0;
    while let Some(batch) = search.next_batch().await {
        if let Some(error) = batch.error {
            unreadable += 1;
            eprintln!("hoplix-cli: {}", describe(error));
        }
        for hit in batch.hits {
            let marker = if hit.entry.is_directory() { "/" } else { "" };
            println!("{}{marker}", shown_name(&hit.path));
        }
    }
    opened.file_system.close().await;
    if unreadable > 0 {
        return Err(format!("{unreadable} folder(s) could not be read"));
    }
    Ok(())
}

pub(crate) async fn make_directory(target: &Target, options: &Options) -> Result<(), String> {
    let opened = open(target, options).await?;
    opened
        .file_system
        .create_directory(&opened.path)
        .await
        .map_err(describe)?;
    opened.file_system.close().await;
    Ok(())
}

pub(crate) async fn remove(
    target: &Target,
    recursive: bool,
    options: &Options,
) -> Result<(), String> {
    let opened = open(target, options).await?;
    let file_system = opened.file_system.as_ref();
    let entry = file_system.metadata(&opened.path).await.map_err(describe)?;
    let result = if entry.is_directory() && !entry.is_link {
        if recursive {
            remove_recursive(file_system, &opened.path).await
        } else {
            file_system.remove_directory(&opened.path).await
        }
    } else {
        file_system.remove_file(&opened.path).await
    };
    result.map_err(describe)?;
    file_system.close().await;
    Ok(())
}

pub(crate) async fn move_entry(
    from: &Target,
    to: &Target,
    options: &Options,
) -> Result<(), String> {
    let same = match (from, to) {
        (Target::Local(_), Target::Local(_)) => true,
        (Target::Remote(a), Target::Remote(b)) => a.same_server(b),
        (Target::Site(a), Target::Site(b)) => a.reference == b.reference,
        _ => false,
    };
    if !same {
        return Err("mv only works within the same server".to_string());
    }
    let opened = open(from, options).await?;
    let destination = match to {
        Target::Local(path) => path.clone(),
        Target::Remote(remote) => resolve(&opened, &remote.path).await?,
        Target::Site(site) => {
            let path = site
                .path
                .as_ref()
                .ok_or("mv needs a path in the destination")?;
            resolve(&opened, path).await?
        }
    };
    opened
        .file_system
        .rename(&opened.path, &destination)
        .await
        .map_err(describe)?;
    opened.file_system.close().await;
    Ok(())
}
