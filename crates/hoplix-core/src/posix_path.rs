// Paths

pub(crate) fn join(base: &str, name: &str) -> String {
    let base = base.trim_end_matches('/');
    format!("{base}/{name}")
}

pub(crate) fn file_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

pub(crate) fn parent(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.rfind('/') {
        Some(0) => Some("/".to_string()),
        Some(index) => Some(trimmed[..index].to_string()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_paths_join_and_split() {
        assert_eq!(join("/", "etc"), "/etc");
        assert_eq!(join("/home/demo/", "file"), "/home/demo/file");
        assert_eq!(parent("/home/demo"), Some("/home".to_string()));
        assert_eq!(parent("/home/"), Some("/".to_string()));
        assert_eq!(parent("/"), None);
        assert_eq!(parent("relative"), None);
        assert_eq!(file_name("/srv/a\\b.txt"), "a\\b.txt");
        assert_eq!(file_name("/srv/dir/"), "dir");
        assert_eq!(file_name("/"), "/");
    }
}
