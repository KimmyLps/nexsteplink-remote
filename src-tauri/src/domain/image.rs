//! Names of container images, and the tags that number their versions.

use crate::error::{AppError, AppResult};

const MAX_NAME: usize = 255;
const MAX_TAG: usize = 128;

/// An image as written in a workload: `registry.example.com:5555/group/app:1.8.2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef<'a> {
    pub name: &'a str,
    pub tag: Option<&'a str>,
    pub digest: Option<&'a str>,
}

impl<'a> ImageRef<'a> {
    pub fn parse(text: &'a str) -> Self {
        let (rest, digest) = match text.split_once('@') {
            Some((rest, digest)) => (rest, Some(digest)),
            None => (text, None),
        };
        // A colon before the last slash belongs to the registry's port.
        let path = rest.rfind('/').map_or(0, |slash| slash + 1);
        let (name, tag) = match rest[path..].rfind(':') {
            Some(colon) => (&rest[..path + colon], Some(&rest[path + colon + 1..])),
            None => (rest, None),
        };
        Self { name, tag, digest }
    }

    /// What tells this version from others.
    pub fn version(&self) -> &'a str {
        self.tag.or(self.digest).unwrap_or("latest")
    }
}

/// Checks an image name without a tag. What passes means nothing special to a shell.
pub fn image_name(text: &str) -> AppResult<String> {
    let name = text.trim();
    let image = ImageRef::parse(name);
    if image.tag.is_some() || image.digest.is_some() {
        return Err(AppError::validation(
            "Enter the image name without a tag, such as registry.example.com/shop.",
        ));
    }
    let is_part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c))
    };
    if name.len() > MAX_NAME || !name.split('/').all(is_part) {
        return Err(AppError::validation("This isn't a valid image name."));
    }
    Ok(name.to_owned())
}

/// Checks a tag. What passes means nothing special to a shell.
pub fn image_tag(text: &str) -> AppResult<String> {
    let tag = text.trim();
    let starts_well = tag.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    if !starts_well || tag.len() > MAX_TAG || !tag.chars().all(is_plain) {
        return Err(AppError::validation(
            "Enter only the tag, such as 1.8.2, without the image name.",
        ));
    }
    Ok(tag.to_owned())
}

/// Which part of a three-part number goes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Major,
    Minor,
    Patch,
}

/// The version after `tag`, or `None` when it isn't three numbers. `1.8.2-rc1` leads to `1.8.2`.
pub fn next_version(tag: &str, part: Part) -> Option<String> {
    let (prefix, rest) = match tag.strip_prefix('v') {
        Some(rest) => ("v", rest),
        None => ("", tag),
    };
    let (numbers, is_early) = match rest.split_once('-') {
        Some((_, "")) => return None,
        Some((numbers, _)) => (numbers, true),
        None => (rest, false),
    };
    let mut numbers = numbers.split('.').map(|number| {
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| number.parse::<u64>().ok()).flatten()
    });
    let (major, minor, patch) = (numbers.next()??, numbers.next()??, numbers.next()??);
    if numbers.next().is_some() {
        return None;
    }
    let (major, minor, patch) = match part {
        Part::Major => (major.checked_add(1)?, 0, 0),
        Part::Minor => (major, minor.checked_add(1)?, 0),
        Part::Patch if is_early => (major, minor, patch),
        Part::Patch => (major, minor, patch.checked_add(1)?),
    };
    Some(format!("{prefix}{major}.{minor}.{patch}"))
}

/// The same, passing over versions that were used before.
pub fn next_unused(tag: &str, part: Part, is_used: impl Fn(&str) -> bool) -> Option<String> {
    let mut next = next_version(tag, part)?;
    for _ in 0..1000 {
        if !is_used(&next) {
            return Some(next);
        }
        next = next_version(&next, part)?;
    }
    None
}

/// `day`, or `day.1` and so on for more versions on the same day.
pub fn dated(day: &str, is_used: impl Fn(&str) -> bool) -> String {
    if !is_used(day) {
        return day.to_owned();
    }
    (1..1000)
        .map(|number| format!("{day}.{number}"))
        .find(|tag| !is_used(tag))
        .unwrap_or_else(|| day.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_not_a_tag() {
        let image = ImageRef::parse("registry.example.com:5555/group/project/app/uat:2.0.1");
        assert_eq!(
            image.name,
            "registry.example.com:5555/group/project/app/uat"
        );
        assert_eq!((image.tag, image.version()), (Some("2.0.1"), "2.0.1"));

        let image = ImageRef::parse("registry.example.com:5555/group/app");
        assert_eq!((image.tag, image.version()), (None, "latest"));

        let image = ImageRef::parse("redis:7@sha256:abc");
        assert_eq!(
            (image.name, image.tag, image.digest),
            ("redis", Some("7"), Some("sha256:abc"))
        );
        assert_eq!(ImageRef::parse("redis@sha256:abc").version(), "sha256:abc");
    }

    #[test]
    fn names_and_tags_are_safe_in_a_shell() {
        assert!(image_name(" registry.example.com:5555/group/app/uat ").is_ok());
        for bad in [
            "",
            "shop:1.0",
            "a//b",
            "/a",
            "a b",
            "a;b",
            "$(id)",
            "-v",
            "a/-b",
            "a@sha256:1",
        ] {
            assert!(image_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(image_tag(" 1.8.2 ").unwrap(), "1.8.2");
        for bad in ["", "-1", "a b", "shop:1", "a/b", "1;id", "1\n2", "`id`"] {
            assert!(image_tag(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn versions_count_up() {
        let next = |tag| next_version(tag, Part::Patch);
        assert_eq!(next("2.0.1").as_deref(), Some("2.0.2"));
        assert_eq!(next("v1.9.9").as_deref(), Some("v1.9.10"));
        assert_eq!(next("1.8.2-rc1").as_deref(), Some("1.8.2"));
        assert_eq!(next_version("1.8.2", Part::Minor).as_deref(), Some("1.9.0"));
        assert_eq!(next_version("1.8.2", Part::Major).as_deref(), Some("2.0.0"));
        for odd in [
            "latest", "1.8", "1.2.3.4", "dev-214", "1.+2.3", "", "1.2.3-",
        ] {
            assert_eq!(next(odd), None, "{odd}");
        }
        let used = ["2.0.2", "2.0.3"];
        let next = next_unused("2.0.1", Part::Patch, |tag| used.contains(&tag));
        assert_eq!(next.as_deref(), Some("2.0.4"));
        assert_eq!(dated("2026.12.29", |_| false), "2026.12.29");
        assert_eq!(
            dated("2026.12.29", |tag| tag == "2026.12.29"),
            "2026.12.29.1"
        );
    }
}
