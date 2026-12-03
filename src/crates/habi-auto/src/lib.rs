// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! Auto edit: raw media and plain instructions in, an edited Habi project
//! out. The footage is read first ([`brief`]), then a model edits a new
//! project with Habi's own tools and the run's asset tools ([`assets`]):
//! Claude Code on this Mac ([`claude_code`]), or any model through an API
//! ([`agent`]).
//!
//! The run never touches the person's project. It makes a new one beside
//! it, so the worst a run can do is make a poor edit nobody has to keep.

pub mod agent;
pub mod assets;
pub mod brief;
pub mod claude_code;
pub mod mcp;
pub mod plan;
pub mod prompt;
pub mod styles;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use habi_host::AppDirs;
use serde_json::{Value, json};

pub use plan::{Plan, Scene};

/// Which model does the editing.
#[derive(Clone, Debug)]
pub enum Provider {
    /// Claude Code on this Mac, on the person's Claude plan; `model` is a
    /// `--model` alias or id, the CLI's own default when empty.
    ClaudeCode {
        /// The model alias or id; empty for the CLI's default.
        model: String,
    },
    /// A model through its API.
    Api(agent::Api),
}

/// One auto edit.
#[derive(Clone, Debug)]
pub struct Job {
    /// The footage, music and pictures to use.
    pub files: Vec<PathBuf>,
    /// What the person wants.
    pub instructions: String,
    /// The Brand Nat style codes to use; empty lets the model pick.
    pub styles: Vec<String>,
    /// The folder the new project goes in.
    pub location: PathBuf,
    /// The new project's name; a number follows when it is taken.
    pub name: String,
    /// Which model edits.
    pub provider: Provider,
    /// The FLUX environment, when not the usual one.
    pub flux: Option<PathBuf>,
    /// This app's own executable, which serves the tools to Claude Code.
    pub exe: PathBuf,
}

/// What a run made.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The new project's folder.
    pub project: PathBuf,
    /// The model's account of the edit.
    pub summary: String,
}

/// Runs `job` to the end in one go, with no plan to check first. Blocks
/// for the whole run, minutes at least: run it on its own thread.
/// `progress` hears a line at each step.
pub fn run(
    job: &Job,
    dirs: &AppDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<Outcome, String> {
    let claude = check(job)?;
    let (project, brief) = prepare(job, None, dirs, progress)?;
    edit(job, claude, &project, &brief, None, dirs, cancel, progress)
}

/// A plan made and waiting to be checked: the new project it belongs to,
/// which holds the footage's brief, and the scenes.
#[derive(Clone, Debug)]
pub struct Planned {
    /// The new project's folder.
    pub project: PathBuf,
    /// The scenes the model proposes.
    pub plan: Plan,
}

/// Plans `job` as scenes and builds nothing: the new project is made and
/// the footage read, and the plan saved beside the brief. Given the
/// project of an earlier plan, it plans again from that brief rather than
/// reading the footage again.
pub fn plan(
    job: &Job,
    again: Option<&Path>,
    dirs: &AppDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<Planned, String> {
    let claude = check(job)?;
    let (project, brief) = prepare(job, again, dirs, progress)?;
    let folder = project.join("autoedit");
    let task = prompt::plan_task(&job.instructions, &job.styles, &brief);
    progress("Planning the scenes".to_owned());
    let answer = match (&job.provider, claude) {
        (Provider::ClaudeCode { model }, Some(claude)) => claude_code::run(
            &claude,
            &job.exe,
            &project,
            &folder,
            None,
            Some(model),
            prompt::PLAN_SYSTEM,
            &task,
            false,
            cancel,
            progress,
        )?,
        (Provider::Api(api), _) => {
            agent::ask(api, prompt::PLAN_SYSTEM, &task, &frame_paths(&brief))?
        }
        (Provider::ClaudeCode { .. }, None) => unreachable!("checked above"),
    };
    let plan = Plan::parse(&answer)?;
    plan.save(&project)?;
    Ok(Planned { project, plan })
}

/// Builds `plan` into the project [`plan`] made, as the person left it.
pub fn build(
    job: &Job,
    project: &Path,
    plan: &Plan,
    dirs: &AppDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<Outcome, String> {
    plan.check()?;
    let claude = check(job)?;
    plan.save(project)?;
    let text = std::fs::read_to_string(project.join("autoedit").join("brief.json"))
        .map_err(|error| format!("the footage's brief is gone, plan again: {error}"))?;
    let brief: Value = serde_json::from_str(&text)
        .map_err(|error| format!("the footage's brief could not be read: {error}"))?;
    edit(
        job,
        claude,
        project,
        &brief,
        Some(plan),
        dirs,
        cancel,
        progress,
    )
}

/// Refuses a job that cannot run, before anything is made, and finds
/// Claude Code when it is the one to run it.
fn check(job: &Job) -> Result<Option<PathBuf>, String> {
    if job.instructions.trim().is_empty() {
        return Err("say what the edit should be".to_owned());
    }
    if job.files.is_empty() {
        return Err("add the media to edit".to_owned());
    }
    if let Some(missing) = job.files.iter().find(|file| !file.is_file()) {
        return Err(format!("{} is not there", missing.display()));
    }
    // Check the model can be reached before minutes of reading footage.
    match &job.provider {
        Provider::ClaudeCode { .. } => Ok(Some(claude_code::find().ok_or(
            "Claude Code is not installed: install it from claude.com/claude-code, \
             or choose an API model in Settings > AI",
        )?)),
        Provider::Api(agent::Api::Anthropic { key, .. }) if key.trim().is_empty() => {
            Err("add a Claude API key in Settings > AI".to_owned())
        }
        Provider::Api(_) => Ok(None),
    }
}

/// The new project and the brief of its footage: made and read, or, for
/// `again`, the earlier ones when its brief is still there.
fn prepare(
    job: &Job,
    again: Option<&Path>,
    dirs: &AppDirs,
    progress: &mut dyn FnMut(String),
) -> Result<(PathBuf, Value), String> {
    if let Some(project) = again
        && let Ok(text) = std::fs::read_to_string(project.join("autoedit").join("brief.json"))
        && let Ok(brief) = serde_json::from_str::<Value>(&text)
    {
        return Ok((project.to_path_buf(), brief));
    }
    progress("Making the project".to_owned());
    let project = create_project(job)?;
    let brief = brief::write(&job.files, &project.join("autoedit"), dirs, progress)?;
    Ok((project, brief))
}

/// The edit itself: the model at work in `project`, from the brief and,
/// when there is one, the approved plan.
#[allow(clippy::too_many_arguments)]
fn edit(
    job: &Job,
    claude: Option<PathBuf>,
    project: &Path,
    brief: &Value,
    plan: Option<&Plan>,
    dirs: &AppDirs,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<Outcome, String> {
    let folder = project.join("autoedit");
    let task = prompt::task(
        &job.instructions,
        &project.display().to_string(),
        &job.styles,
        brief,
        plan,
    );
    let pictures = frame_paths(brief);

    progress("Editing".to_owned());
    let summary = match (&job.provider, claude) {
        (Provider::ClaudeCode { model }, Some(claude)) => claude_code::run(
            &claude,
            &job.exe,
            project,
            &folder,
            job.flux.as_deref(),
            Some(model),
            prompt::SYSTEM,
            &task,
            true,
            cancel,
            progress,
        )?,
        (Provider::Api(api), _) => {
            let mut habi = habi_api::Api::new(Arc::new(|_| {}))?;
            habi.restrict_writes_to(vec![project.to_path_buf()]);
            let assets = assets::Assets::new(&folder, dirs.clone(), job.flux.clone());
            let mut tools = agent::Tools::new(habi_mcp::Headless::with_api(habi), assets);
            let path = json!({ "path": project.display().to_string() });
            let opened = tools.call("project_open", path.clone(), cancel);
            if opened.is_error {
                return Err(format!(
                    "the new project could not be opened: {}",
                    opened.text
                ));
            }
            let summary = agent::run(
                api,
                &mut tools,
                prompt::SYSTEM,
                &task,
                &pictures,
                cancel,
                progress,
            )?;
            // Saved whatever the model remembered to do.
            let saved = tools.call("project_save", path.clone(), cancel);
            if saved.is_error {
                return Err(format!("the edit could not be saved: {}", saved.text));
            }
            tools.call("project_close", path, cancel);
            summary
        }
        (Provider::ClaudeCode { .. }, None) => unreachable!("checked above"),
    };
    std::fs::write(folder.join("summary.txt"), &summary).ok();
    Ok(Outcome {
        project: project.to_path_buf(),
        summary,
    })
}

/// `habi --auto-edit`: a run from the command line. Progress goes to
/// standard error; the project's folder and the model's summary to
/// standard output.
///
/// `--instructions <TEXT>` (required), `--provider claude-code|anthropic|openai`
/// (claude-code by default), `--model <ID>`, `--base-url <URL>` for
/// openai, `--out <FOLDER>` (beside the first file by default), `--name
/// <NAME>`, `--flux <VENV>`, `--styles "H10 C9 L4"` (Brand Nat codes; the
/// model picks when left out), then the files. The API key comes from
/// `HABI_AI_KEY`, or `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`.
///
/// `--step plan` makes the project and its scene plan and stops: the plan
/// is `autoedit/plan.json` there, to read and change. `--step build
/// --project <FOLDER>` then builds that plan as it stands.
pub fn cli(args: &[String], exe: PathBuf) -> Result<(), String> {
    let mut options = std::collections::HashMap::new();
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some(name) => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("--{name} needs a value"))?;
                options.insert(name.to_owned(), value.clone());
            }
            None => files.push(PathBuf::from(arg)),
        }
    }
    let option = |name: &str| options.get(name).cloned().unwrap_or_default();
    let key = |fallback: &str| {
        std::env::var("HABI_AI_KEY")
            .or_else(|_| std::env::var(fallback))
            .unwrap_or_default()
    };
    let provider = match options
        .get("provider")
        .map(String::as_str)
        .unwrap_or("claude-code")
    {
        "claude-code" => Provider::ClaudeCode {
            model: option("model"),
        },
        "anthropic" => Provider::Api(agent::Api::Anthropic {
            key: key("ANTHROPIC_API_KEY"),
            model: options
                .get("model")
                .cloned()
                .unwrap_or_else(|| agent::CLAUDE_MODEL.to_owned()),
        }),
        "openai" => Provider::Api(agent::Api::OpenAi {
            base_url: options
                .get("base-url")
                .cloned()
                .ok_or("--provider openai needs --base-url")?,
            key: key("OPENAI_API_KEY"),
            model: options
                .get("model")
                .cloned()
                .ok_or("--provider openai needs --model")?,
        }),
        other => {
            return Err(format!(
                "no provider {other}: claude-code, anthropic or openai"
            ));
        }
    };
    let location = match options.get("out") {
        Some(out) => PathBuf::from(out),
        None => files
            .first()
            .and_then(|file| file.parent())
            .map(Path::to_path_buf)
            .ok_or("add the media to edit")?,
    };
    let job = Job {
        files,
        instructions: option("instructions"),
        styles: styles::codes(&option("styles")),
        location,
        name: options
            .get("name")
            .cloned()
            .unwrap_or_else(|| "Auto edit".to_owned()),
        provider,
        flux: options.get("flux").map(PathBuf::from),
        exe,
    };
    let dirs = AppDirs::locate()?;
    let cancel = AtomicBool::new(false);
    let mut progress = |line: String| eprintln!("  {line}");
    let outcome = match options.get("step").map(String::as_str) {
        None | Some("all") => run(&job, &dirs, &cancel, &mut progress)?,
        Some("plan") => {
            let planned = plan(&job, None, &dirs, &cancel, &mut progress)?;
            println!(
                "{}\n\n{}",
                planned.project.join("autoedit").join("plan.json").display(),
                planned.plan.brief()
            );
            return Ok(());
        }
        Some("build") => {
            let project = PathBuf::from(
                options
                    .get("project")
                    .ok_or("--step build needs --project, the folder --step plan made")?,
            );
            let plan = Plan::load(&project)?;
            build(&job, &project, &plan, &dirs, &cancel, &mut progress)?
        }
        Some(other) => return Err(format!("no step {other}: plan, build or all")),
    };
    println!("{}\n\n{}", outcome.project.display(), outcome.summary);
    Ok(())
}

/// The new project, sized like the first file with a picture, under the
/// first free name.
fn create_project(job: &Job) -> Result<PathBuf, String> {
    let (width, height) = job
        .files
        .iter()
        .find_map(|file| {
            let video = habi_media::probe(file).ok()?.video?;
            Some((video.width, video.height))
        })
        .unwrap_or((1920, 1080));
    let location = job.location.display().to_string();
    let mut last = String::new();
    for attempt in 1..=99 {
        let name = if attempt == 1 {
            job.name.clone()
        } else {
            format!("{} {attempt}", job.name)
        };
        if Path::new(&location)
            .join(habi_host::projects::folder_name(&name))
            .exists()
        {
            continue;
        }
        match habi_host::projects::create(&location, &name, width, height, 30, 1, [0, 0, 0, 255]) {
            Ok(info) => return Ok(PathBuf::from(info.path)),
            Err(error) => last = error,
        }
    }
    Err(format!("could not make the project: {last}"))
}

/// The frames the brief saved, to show the model with the task.
fn frame_paths(brief: &Value) -> Vec<PathBuf> {
    brief["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| file["frames"].as_array().cloned().unwrap_or_default())
        .filter_map(|frame| frame.get(1)?.as_str().map(PathBuf::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frames_in_a_brief_are_found() {
        let brief = json!({ "files": [
            { "frames": [[1.0, "/a/1.jpg"], [2.0, "/a/2.jpg"]] },
            { "name": "music.wav" },
        ] });
        assert_eq!(
            frame_paths(&brief),
            vec![PathBuf::from("/a/1.jpg"), PathBuf::from("/a/2.jpg")]
        );
    }

    #[test]
    fn a_run_without_instructions_or_media_is_refused_before_anything_is_made() {
        let scratch = tempfile::tempdir().unwrap();
        let job = Job {
            files: vec![],
            instructions: "a reel".into(),
            styles: vec![],
            location: scratch.path().to_owned(),
            name: "Auto edit".into(),
            provider: Provider::ClaudeCode {
                model: String::new(),
            },
            flux: None,
            exe: PathBuf::from("habi"),
        };
        let dirs = AppDirs::under(scratch.path());
        let error = run(&job, &dirs, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert!(error.contains("media"), "{error}");
        assert_eq!(
            std::fs::read_dir(scratch.path()).unwrap().count(),
            0,
            "nothing made"
        );
    }
}
