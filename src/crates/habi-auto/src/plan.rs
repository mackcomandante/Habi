// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! A scene plan: the edit as a list of scenes, written by the model before
//! anything is built, checked and changed by the person, then built
//! exactly. Kept as `autoedit/plan.json` in the new project.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The edit, scene by scene.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// The idea of the whole edit, in a sentence.
    #[serde(default)]
    pub summary: String,
    /// The music under it, described.
    #[serde(default)]
    pub music: String,
    /// The scenes, in the order they play.
    #[serde(default)]
    pub scenes: Vec<Scene>,
}

/// One scene: a stretch of one file and what happens over it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// A short name, such as "Hook".
    #[serde(default)]
    pub title: String,
    /// The source file's name, as the brief gives it.
    #[serde(default)]
    pub file: String,
    /// Where the scene starts in that file, in seconds.
    #[serde(default)]
    pub from: f64,
    /// Where it ends.
    #[serde(default)]
    pub to: f64,
    /// The lines kept, as spoken.
    #[serde(default)]
    pub say: String,
    /// What happens: the shot, the move, the feel.
    #[serde(default)]
    pub direction: String,
    /// Brand Nat style codes, such as "H10 C5".
    #[serde(default)]
    pub styles: String,
    /// What goes over it: B-roll, titles, a music change.
    #[serde(default)]
    pub over: String,
}

impl Scene {
    /// How long the scene plays, in seconds.
    pub fn length(&self) -> f64 {
        (self.to - self.from).max(0.0)
    }
}

impl Plan {
    /// How long the whole edit plays, in seconds.
    pub fn length(&self) -> f64 {
        self.scenes.iter().map(Scene::length).sum()
    }

    /// The plan in a model's answer: the JSON object in it, even with
    /// words or a code fence around it. Refused when it has no scenes or
    /// a scene that ends before it starts.
    pub fn parse(answer: &str) -> Result<Plan, String> {
        let (Some(start), Some(end)) = (answer.find('{'), answer.rfind('}')) else {
            return Err("the model gave no scene plan".to_owned());
        };
        let plan: Plan = serde_json::from_str(&answer[start..=end.max(start)])
            .map_err(|error| format!("the model's scene plan could not be read: {error}"))?;
        plan.check()?;
        Ok(plan)
    }

    /// Refuses a plan that cannot be built.
    pub fn check(&self) -> Result<(), String> {
        if self.scenes.is_empty() {
            return Err("the plan has no scenes".to_owned());
        }
        for (index, scene) in self.scenes.iter().enumerate() {
            if scene.file.trim().is_empty() {
                return Err(format!("scene {} has no file", index + 1));
            }
            if !(scene.from >= 0.0 && scene.to > scene.from) {
                return Err(format!("scene {} ends before it starts", index + 1));
            }
        }
        Ok(())
    }

    /// The plan as the build is told it: numbered scenes, in order.
    pub fn brief(&self) -> String {
        let mut text = String::new();
        if !self.summary.is_empty() {
            text.push_str(&format!("The idea: {}\n", self.summary));
        }
        if !self.music.is_empty() {
            text.push_str(&format!("Music: {}\n", self.music));
        }
        for (index, scene) in self.scenes.iter().enumerate() {
            text.push_str(&format!(
                "{}. {} - {} from {:.2} s to {:.2} s ({:.1} s)\n",
                index + 1,
                if scene.title.is_empty() {
                    "Scene"
                } else {
                    &scene.title
                },
                scene.file,
                scene.from,
                scene.to,
                scene.length()
            ));
            for (label, value) in [
                ("Direction", &scene.direction),
                ("Says", &scene.say),
                ("Styles", &scene.styles),
                ("Over it", &scene.over),
            ] {
                if !value.trim().is_empty() {
                    text.push_str(&format!("   {label}: {}\n", value.trim()));
                }
            }
        }
        text
    }

    /// Reads `autoedit/plan.json` in `project`.
    pub fn load(project: &Path) -> Result<Plan, String> {
        let text = std::fs::read_to_string(project.join("autoedit").join("plan.json"))
            .map_err(|error| format!("the scene plan could not be read: {error}"))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("the scene plan could not be read: {error}"))
    }

    /// Writes `autoedit/plan.json` in `project`.
    pub fn save(&self, project: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        std::fs::write(project.join("autoedit").join("plan.json"), text)
            .map_err(|error| format!("the scene plan could not be saved: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_read_out_of_a_chatty_answer() {
        let answer = "Here is the plan:\n```json\n{\"summary\": \"A reel\", \"scenes\": [\
            {\"title\": \"Hook\", \"file\": \"a.mp4\", \"from\": 12, \"to\": 18.5, \"direction\": \"Push in\"},\
            {\"file\": \"a.mp4\", \"from\": 30, \"to\": 40}]}\n```\nDone.";
        let plan = Plan::parse(answer).unwrap();
        assert_eq!(plan.scenes.len(), 2);
        assert_eq!(plan.scenes[0].title, "Hook");
        assert!((plan.length() - 16.5).abs() < 1e-9);
        let brief = plan.brief();
        assert!(
            brief.contains("1. Hook - a.mp4 from 12.00 s to 18.50 s"),
            "{brief}"
        );
        assert!(brief.contains("Direction: Push in") && brief.contains("2. Scene"));
    }

    #[test]
    fn a_plan_that_cannot_be_built_is_refused() {
        assert!(Plan::parse("no plan here").is_err());
        assert!(Plan::parse("{\"scenes\": []}").is_err());
        let backwards = "{\"scenes\": [{\"file\": \"a.mp4\", \"from\": 5, \"to\": 2}]}";
        assert!(Plan::parse(backwards).unwrap_err().contains("scene 1"));
    }

    #[test]
    fn a_plan_survives_a_save_and_a_load() {
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join("autoedit")).unwrap();
        let plan = Plan {
            summary: "A reel".into(),
            scenes: vec![Scene {
                file: "a.mp4".into(),
                to: 3.0,
                ..Scene::default()
            }],
            ..Plan::default()
        };
        plan.save(project.path()).unwrap();
        assert_eq!(Plan::load(project.path()).unwrap(), plan);
    }
}
