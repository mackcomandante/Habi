// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! The Brand Nat styles: the house's named editing styles, each with a
//! short code (H10, C9, L4...), read from the style reference shipped
//! with the crate. A run is told the styles the person chose, or picks
//! four to six that fit when none were chosen.

use std::sync::OnceLock;

/// The style reference, as the Brand Nat Style Guide writes it.
const REFERENCE: &str = include_str!("../styles.md");

/// One style.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Its code, such as "H10".
    pub code: String,
    /// Its name, such as "Two-weight title".
    pub name: String,
    /// What it looks like.
    pub description: String,
    /// Its group's place in [`groups`].
    pub group: usize,
}

/// A group of styles: its name and what it is for.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Its name, such as "Hook".
    pub name: String,
    /// The line under its heading.
    pub note: String,
}

struct Catalogue {
    groups: Vec<Group>,
    styles: Vec<Style>,
}

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| parse(REFERENCE))
}

/// Reads "## H · Hook" headings, the line under each, and
/// "- **H1 Name**: description" items.
fn parse(text: &str) -> Catalogue {
    let mut groups: Vec<Group> = Vec::new();
    let mut styles = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix("## ") {
            let name = heading.split_once('·').map_or(heading, |(_, name)| name);
            groups.push(Group {
                name: name.trim().to_owned(),
                note: String::new(),
            });
        } else if let Some(item) = line.strip_prefix("- **") {
            let (Some(group), Some((title, description))) =
                (groups.len().checked_sub(1), item.split_once("**:"))
            else {
                continue;
            };
            let Some((code, name)) = title.split_once(' ') else {
                continue;
            };
            styles.push(Style {
                code: code.to_owned(),
                name: name.trim().to_owned(),
                description: description.trim().to_owned(),
                group,
            });
        } else if let Some(group) = groups.last_mut()
            && group.note.is_empty()
            && !line.is_empty()
        {
            group.note = line.to_owned();
        }
    }
    Catalogue { groups, styles }
}

/// The groups, in the guide's order.
pub fn groups() -> &'static [Group] {
    &catalogue().groups
}

/// Every style, in the guide's order.
pub fn all() -> &'static [Style] {
    &catalogue().styles
}

/// The style with this code, in any case.
pub fn find(code: &str) -> Option<&'static Style> {
    all()
        .iter()
        .find(|style| style.code.eq_ignore_ascii_case(code))
}

/// The known codes in `text` ("H10 c9, L4"), each once, in the order
/// written; anything else is left out.
pub fn codes(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(style) = find(word)
            && !found.contains(&style.code)
        {
            found.push(style.code.clone());
        }
    }
    found
}

/// What the model is told about style: the chosen styles, or the whole
/// guide to pick from when none were chosen.
pub fn brief(chosen: &[String]) -> String {
    let line = |style: &Style| {
        format!(
            "- {} {} ({}): {}",
            style.code,
            style.name,
            groups()[style.group].name,
            style.description
        )
    };
    let picked: Vec<&Style> = chosen.iter().filter_map(|code| find(code)).collect();
    if picked.is_empty() {
        let guide: Vec<String> = all().iter().map(line).collect();
        format!(
            "No styles were chosen: pick 4 to 6 from the Brand Nat styles below that fit the \
             footage and the instructions, and name their codes in the summary.\n{}",
            guide.join("\n")
        )
    } else {
        let lines: Vec<String> = picked.into_iter().map(line).collect();
        format!(
            "Use exactly these Brand Nat styles, and name their codes in the summary:\n{}",
            lines.join("\n")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_is_read_whole() {
        let names: Vec<&str> = groups().iter().map(|group| group.name.as_str()).collect();
        assert_eq!(names.first(), Some(&"Hook"));
        assert_eq!(names.len(), 10, "{names:?}");
        assert!(all().len() > 100, "{}", all().len());
        let h10 = find("h10").unwrap();
        assert_eq!(h10.name, "Two-weight title");
        assert_eq!(groups()[h10.group].name, "Hook");
        assert!(groups()[0].note.starts_with("The first"));
    }

    #[test]
    fn codes_are_picked_out_of_pasted_text() {
        assert_eq!(
            codes("Edit raw.mp4 with h10 C9, L4 X1 C9 Z99"),
            vec!["H10", "C9", "L4", "X1"]
        );
    }

    #[test]
    fn the_brief_names_the_chosen_styles_or_offers_the_guide() {
        let chosen = brief(&["C9".to_owned()]);
        assert!(chosen.contains("Staircase captions") && !chosen.contains("Chunky title"));
        assert!(brief(&[]).contains("pick 4 to 6") && brief(&[]).contains("H1 Chunky title"));
    }
}
