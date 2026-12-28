//! Splits the answer of a script that prints `@@name` before each part.

use std::collections::HashMap;

pub struct Sections<'a>(HashMap<&'a str, Vec<&'a str>>);

impl<'a> Sections<'a> {
    pub fn parse(text: &'a str) -> Self {
        let mut sections = HashMap::new();
        let mut current: Option<(&str, Vec<&str>)> = None;
        // The first section of a name wins, so text a program prints can't replace one.
        let mut keep = |section: Option<(&'a str, Vec<&'a str>)>| {
            if let Some((name, lines)) = section {
                sections.entry(name).or_insert(lines);
            }
        };
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("@@") {
                keep(current.replace((name, Vec::new())));
            } else if let Some((_, lines)) = &mut current {
                lines.push(line);
            }
        }
        keep(current);
        Self(sections)
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn lines(&self, name: &str) -> impl Iterator<Item = &'a str> {
        self.0.get(name).into_iter().flatten().copied()
    }

    pub fn first(&self, name: &str) -> Option<&'a str> {
        self.lines(name).next()
    }
}
