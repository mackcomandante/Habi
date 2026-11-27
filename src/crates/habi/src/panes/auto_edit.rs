// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! The library's Auto edit page: footage and plain instructions in, a new
//! edited project out, made by the model Settings > AI names. The run is
//! `habi_auto::run` on a worker; this pane holds what the page shows and
//! opens the result when it lands.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::host::{on_ui, pick_files_then, spawn};
use crate::i18n::{t, tf};
use crate::panes::Msg;
use crate::studio::Studio;
use crate::ui::{App, AutoEdit, AutoEditFile, AutoEditStyle};

/// Lines of progress the page keeps: the run's recent steps, not its
/// whole history, which is in `autoedit/` beside the result.
const LOG_LINES: usize = 8;

/// Everything that can happen to the page.
#[derive(Debug)]
pub enum AutoEditMsg {
    /// Add files: open the picker.
    AddFiles,
    /// The files the picker answered with.
    Picked(Vec<PathBuf>),
    /// Take one of the added files off.
    Remove(usize),
    /// Use the open project's media as well.
    UseProject(bool),
    /// Which model edits, by its place in the list.
    Provider(usize),
    /// The instructions, as typed.
    Instructions(String),
    Run,
    Cancel,
    /// A step of the run.
    Progress(String),
    /// The run ended: what it made, or why not.
    Finished(Result<habi_auto::Outcome, String>),
    /// Open the project the last run made.
    OpenResult,
    /// Settings, on the AI page.
    OpenSettings,
    /// Show the run (-1) or a style group's page.
    Page(i32),
    /// Choose a style, or let it go.
    ToggleStyle(String),
    /// The style codes, as typed or pasted.
    Codes(String),
}

/// The page's state.
pub struct AutoEditPane {
    files: Vec<PathBuf>,
    use_project: bool,
    instructions: String,
    log: Vec<String>,
    status: String,
    failed: bool,
    cancel: Option<Arc<AtomicBool>>,
    result: Option<PathBuf>,
    /// The page showing: -1 the run, else a style group.
    page: i32,
    /// The style codes as the field shows them; the chosen styles are
    /// the known codes in it.
    codes: String,
}

impl Default for AutoEditPane {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            use_project: false,
            instructions: String::new(),
            log: Vec::new(),
            status: String::new(),
            failed: false,
            cancel: None,
            result: None,
            page: -1,
            codes: String::new(),
        }
    }
}

impl AutoEditPane {
    /// Applies one message.
    pub fn update(&mut self, msg: AutoEditMsg, studio: &mut Studio) {
        match msg {
            AutoEditMsg::AddFiles => {
                pick_files_then(t("autoEdit.addFiles"), None, |studio, _, _, paths| {
                    studio.handle(Msg::AutoEdit(AutoEditMsg::Picked(paths)));
                })
            }
            AutoEditMsg::Picked(paths) => {
                for path in paths {
                    if !self.files.contains(&path) {
                        self.files.push(path);
                    }
                }
            }
            AutoEditMsg::Remove(index) => {
                if index < self.files.len() {
                    self.files.remove(index);
                }
            }
            AutoEditMsg::UseProject(on) => self.use_project = on,
            AutoEditMsg::Provider(index) => {
                studio.prefs.ai.provider = index.min(2);
                studio.prefs.save(&studio.host.dirs);
            }
            AutoEditMsg::Instructions(text) => self.instructions = text,
            AutoEditMsg::Run => self.run(studio),
            AutoEditMsg::Cancel => {
                if let Some(cancel) = &self.cancel {
                    cancel.store(true, Ordering::Relaxed);
                    self.push(t("autoEdit.cancelling"));
                }
            }
            AutoEditMsg::Progress(line) => self.push(line),
            AutoEditMsg::Finished(result) => {
                self.cancel = None;
                match result {
                    Ok(outcome) => {
                        self.failed = false;
                        self.status = if outcome.summary.trim().is_empty() {
                            t("autoEdit.done")
                        } else {
                            outcome.summary.trim().to_owned()
                        };
                        self.result = Some(outcome.project);
                        studio.notify(&t("autoEdit.done"), false);
                        // The edit is what the person waited for: show it.
                        self.update(AutoEditMsg::OpenResult, studio);
                    }
                    Err(error) => {
                        self.failed = true;
                        self.status = tf("autoEdit.failed", &[&error]);
                    }
                }
            }
            AutoEditMsg::OpenResult => {
                let Some(result) = self.result.clone() else {
                    return;
                };
                match habi_host::projects::open(&result.display().to_string())
                    .and_then(|info| studio.open_project(info))
                {
                    Ok(()) => {}
                    Err(error) => studio.notify(&error, true),
                }
            }
            AutoEditMsg::Page(page) => {
                self.page = page.clamp(-1, habi_auto::styles::groups().len() as i32 - 1);
            }
            AutoEditMsg::ToggleStyle(code) => {
                let mut chosen = habi_auto::styles::codes(&self.codes);
                match chosen.iter().position(|known| *known == code) {
                    Some(index) => {
                        chosen.remove(index);
                    }
                    None => chosen.push(code),
                }
                self.codes = chosen.join(" ");
            }
            AutoEditMsg::Codes(text) => self.codes = text,
            AutoEditMsg::OpenSettings => {
                studio.handle(Msg::Settings(crate::panes::settings::SettingsMsg::Open));
                studio.handle(Msg::Settings(
                    crate::panes::settings::SettingsMsg::PageChanged(
                        crate::panes::settings::AI_PAGE,
                    ),
                ));
            }
        }
    }

    fn push(&mut self, line: String) {
        self.log.push(line);
        let over = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..over);
    }

    /// The files a run uses: the ones added here, then the project's.
    fn sources(&self, studio: &Studio) -> Vec<PathBuf> {
        let mut files = self.files.clone();
        if self.use_project && studio.session.is_some() {
            for item in &studio.project().media {
                let path = PathBuf::from(&item.path);
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
        files
    }

    fn run(&mut self, studio: &mut Studio) {
        if self.cancel.is_some() {
            return;
        }
        let ai = studio.prefs.ai.clone();
        let provider = match ai.provider {
            1 => habi_auto::Provider::Api(habi_auto::agent::Api::Anthropic {
                key: if ai.anthropic_key.is_empty() {
                    std::env::var("ANTHROPIC_API_KEY").unwrap_or_default()
                } else {
                    ai.anthropic_key
                },
                model: if ai.anthropic_model.is_empty() {
                    habi_auto::agent::CLAUDE_MODEL.to_owned()
                } else {
                    ai.anthropic_model
                },
            }),
            2 => {
                if ai.openai_base_url.is_empty() || ai.openai_model.is_empty() {
                    self.failed = true;
                    self.status = t("autoEdit.needsServer");
                    return;
                }
                habi_auto::Provider::Api(habi_auto::agent::Api::OpenAi {
                    base_url: ai.openai_base_url,
                    key: ai.openai_key,
                    model: ai.openai_model,
                })
            }
            _ => habi_auto::Provider::ClaudeCode {
                model: ai.claude_code_model,
            },
        };
        // Beside the open project, or in Movies with none open.
        let (location, name) = match studio.session.as_ref() {
            Some(session) => {
                let path = PathBuf::from(session.path());
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (
                    path.parent().map(PathBuf::from).unwrap_or(path),
                    tf("autoEdit.resultName", &[&name]),
                )
            }
            None => (
                PathBuf::from(crate::studio::home_folder("Movies")),
                t("autoEdit.tab"),
            ),
        };
        let Ok(exe) = std::env::current_exe() else {
            self.failed = true;
            self.status = tf("autoEdit.failed", &[&"this app's own path is unknown"]);
            return;
        };
        let job = habi_auto::Job {
            files: self.sources(studio),
            instructions: self.instructions.trim().to_owned(),
            styles: habi_auto::styles::codes(&self.codes),
            location,
            name,
            provider,
            flux: (!ai.flux.is_empty()).then(|| PathBuf::from(&ai.flux)),
            exe,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        self.log.clear();
        self.status.clear();
        self.failed = false;
        self.result = None;
        let dirs = studio.host.dirs.clone();
        spawn(
            move || {
                habi_auto::run(&job, &dirs, &cancel, &mut |line| {
                    on_ui(move |studio, _, _| {
                        studio.handle(Msg::AutoEdit(AutoEditMsg::Progress(line)));
                    });
                })
            },
            |studio, _, _, result| studio.handle(Msg::AutoEdit(AutoEditMsg::Finished(result))),
        );
    }

    /// What the page shows.
    pub fn publish(&self, app: &App, studio: &Studio) {
        let page = app.global::<AutoEdit>();
        let files: Vec<AutoEditFile> = self
            .files
            .iter()
            .map(|path| AutoEditFile {
                name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
                detail: SharedString::default(),
            })
            .collect();
        page.set_files(ModelRc::new(VecModel::from(files)));
        page.set_use_project(self.use_project);
        page.set_project_count(if studio.session.is_some() {
            studio.project().media.len() as i32
        } else {
            0
        });
        let providers: Vec<SharedString> = [
            "autoEdit.providerClaudeCode",
            "autoEdit.providerClaudeApi",
            "autoEdit.providerOther",
        ]
        .iter()
        .map(|key| t(key).into())
        .collect();
        page.set_providers(ModelRc::new(VecModel::from(providers)));
        page.set_provider(studio.prefs.ai.provider.min(2) as i32);
        page.set_instructions(self.instructions.as_str().into());
        page.set_running(self.cancel.is_some());
        let log: Vec<SharedString> = self.log.iter().map(|line| line.as_str().into()).collect();
        page.set_log(ModelRc::new(VecModel::from(log)));
        page.set_status(self.status.as_str().into());
        page.set_failed(self.failed);
        page.set_has_result(self.result.is_some());
        self.publish_styles(&page);
    }

    /// The style groups, and the styles of the one showing.
    fn publish_styles(&self, page: &AutoEdit) {
        use habi_auto::styles;
        let chosen = styles::codes(&self.codes);
        let groups: Vec<SharedString> = styles::groups()
            .iter()
            .map(|group| group.name.as_str().into())
            .collect();
        let counts: Vec<i32> = (0..groups.len())
            .map(|group| {
                chosen
                    .iter()
                    .filter(|code| styles::find(code).is_some_and(|style| style.group == group))
                    .count() as i32
            })
            .collect();
        let shown: Vec<AutoEditStyle> = styles::all()
            .iter()
            .filter(|style| style.group as i32 == self.page)
            .map(|style| AutoEditStyle {
                code: style.code.as_str().into(),
                name: style.name.as_str().into(),
                description: style.description.as_str().into(),
                chosen: chosen.contains(&style.code),
            })
            .collect();
        let note = usize::try_from(self.page)
            .ok()
            .and_then(|group| styles::groups().get(group))
            .map(|group| group.note.as_str())
            .unwrap_or_default();
        page.set_style_groups(ModelRc::new(VecModel::from(groups)));
        page.set_style_counts(ModelRc::new(VecModel::from(counts)));
        page.set_page(self.page);
        page.set_style_note(note.into());
        page.set_styles(ModelRc::new(VecModel::from(shown)));
        page.set_codes(self.codes.as_str().into());
    }
}
