use std::fmt;
use std::ops::Deref;

// Types

// Passwords and other secrets in dialogs and messages, kept out of `Debug` output so that a
// later `{:?}`, `dbg!` or panic message cannot print them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretText(String);

// Access

impl SecretText {
    pub fn into_inner(self) -> String {
        self.0
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl From<String> for SecretText {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for SecretText {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}

impl Deref for SecretText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_tests::test_password;

    #[test]
    fn debug_output_hides_the_text() {
        let value = test_password();
        let secret = SecretText::from(value.as_str());
        assert_eq!(format!("{secret:?}"), "***");
        assert!(*secret == *value, "the secret text differs");
        assert!(secret.into_inner() == value, "the inner text differs");
    }
}
