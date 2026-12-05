use std::io;

use super::Hoplix;

// Unreadable files

impl Hoplix {
    pub(crate) fn loaded<T: Default>(&mut self, file: &'static str, result: io::Result<T>) -> T {
        match result {
            Ok(value) => {
                self.unreadable_files.remove(file);
                value
            }
            Err(error) => {
                self.unreadable_files.insert(file);
                self.notice = Some(self.strings.format(
                    "storage.load_failed",
                    &[("file", file), ("detail", &error.to_string())],
                ));
                T::default()
            }
        }
    }

    pub(crate) fn is_unreadable(&self, file: &str) -> bool {
        self.unreadable_files.contains(file)
    }

    pub(crate) fn refuse_unreadable(&mut self, file: &'static str) -> bool {
        if !self.is_unreadable(file) {
            return false;
        }
        self.notice = Some(self.strings.format("storage.not_saved", &[("file", file)]));
        true
    }
}
