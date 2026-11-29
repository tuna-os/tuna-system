//! `os-release`: the name and version that the image build writes.
//!
//! Format: `KEY=value` lines; a value may be in single or double quotes, and a
//! double-quoted value may escape `"`, `\`, `$` and the backtick with `\`.
//! See os-release(5). Anyone can read this file, so it works with no helper.

use std::collections::BTreeMap;
use std::path::Path;

/// The fields of one `os-release` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsRelease(BTreeMap<String, String>);

impl OsRelease {
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            map.insert(key.to_string(), unquote(value.trim()));
        }
        OsRelease(map)
    }

    /// Reads the host's file. In a Flatpak sandbox `/etc/os-release` is the
    /// runtime's, so the host copy at `/run/host` comes first.
    pub fn read_host(root: &Path) -> Self {
        for rel in [
            "run/host/os-release",
            "run/host/usr/lib/os-release",
            "etc/os-release",
            "usr/lib/os-release",
        ] {
            if let Ok(text) = std::fs::read_to_string(root.join(rel)) {
                return Self::parse(&text);
            }
        }
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// The name for a person: `PRETTY_NAME`, then `NAME`.
    pub fn display_name(&self) -> Option<&str> {
        self.get("PRETTY_NAME").or_else(|| self.get("NAME"))
    }

    /// The version for a person: `VERSION_ID`, then `IMAGE_VERSION`, then `BUILD_ID`.
    pub fn display_version(&self) -> Option<&str> {
        self.get("VERSION_ID")
            .or_else(|| self.get("IMAGE_VERSION"))
            .or_else(|| self.get("BUILD_ID"))
    }
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'' {
        return value[1..value.len() - 1].to_string();
    }
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        let inner = &value[1..value.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(n @ ('"' | '\\' | '$' | '`')) => out.push(n),
                    Some(n) => {
                        out.push('\\');
                        out.push(n);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_and_bare_values() {
        let osr = OsRelease::parse(
            "# a comment\nNAME=\"Bonito\"\nVERSION_ID=44\nPRETTY_NAME='Bonito 44'\nBAD LINE\nHOME_URL=\"https://x.example/?a=1&b=2\"\n",
        );
        assert_eq!(osr.get("NAME"), Some("Bonito"));
        assert_eq!(osr.get("VERSION_ID"), Some("44"));
        assert_eq!(osr.display_name(), Some("Bonito 44"));
        assert_eq!(osr.get("HOME_URL"), Some("https://x.example/?a=1&b=2"));
    }

    #[test]
    fn unescapes_double_quoted_values() {
        let osr = OsRelease::parse(r#"PRETTY_NAME="A \"B\" \\ C \$""#);
        assert_eq!(osr.get("PRETTY_NAME"), Some(r#"A "B" \ C $"#));
    }

    #[test]
    fn falls_back_between_version_fields() {
        let osr = OsRelease::parse("IMAGE_VERSION=\"gnome-abc1234\"\nBUILD_ID=abc1234\n");
        assert_eq!(osr.display_version(), Some("gnome-abc1234"));
        let osr = OsRelease::parse("BUILD_ID=abc1234\n");
        assert_eq!(osr.display_version(), Some("abc1234"));
        assert_eq!(OsRelease::default().display_version(), None);
    }

    #[test]
    fn empty_value_counts_as_missing() {
        let osr = OsRelease::parse("PRETTY_NAME=\"\"\nNAME=Tuna\n");
        assert_eq!(osr.display_name(), Some("Tuna"));
    }
}
