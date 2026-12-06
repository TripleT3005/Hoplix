use std::sync::Arc;

use hoplix_core::{
    CaseChange, CaseScope, Counter, Error, FolderNames, RenamePlan, RenameRules, RenameSource,
    RenameStep, Timestamp, apply_step, current_names, folder_name, plan_renames, undo_steps,
};
use iced::Task;

use crate::app::{Dialog, Hoplix, LoadState, Message, Tab, TabId};
use crate::{local_time, ui};

// Constants

pub const PATTERN_INPUT_ID: &str = "batch-rename-pattern";
pub const MAX_PADDING: usize = 12;
pub const PLACEHOLDERS: [&str; 6] = ["[N]", "[E]", "[C]", "[D]", "[T]", "[P]"];

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub steps: Vec<RenameStep>,
    pub done: usize,
    pub undo: bool,
    pub stopping: bool,
    pub names: FolderNames,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: Option<Error>,
    pub done: Vec<RenameStep>,
    pub renamed: Vec<(String, String)>,
    pub undo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRenameDialog {
    pub tab: TabId,
    pub directory: String,
    pub parent: String,
    pub sources: Vec<RenameSource>,
    pub others: Vec<String>,
    pub case_insensitive: bool,
    pub pattern: String,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub first_only: bool,
    pub case: CaseChange,
    pub case_scope: CaseScope,
    pub counter_start: String,
    pub counter_step: String,
    pub counter_padding: String,
    pub plan: RenamePlan,
    pub run: Option<Run>,
    pub failure: Option<Failure>,
}

#[derive(Debug, Clone)]
pub enum BatchRenameMessage {
    Open(Option<TabId>),
    Pattern(String),
    Insert(&'static str),
    Find(String),
    Replace(String),
    CaseSensitive(bool),
    FirstOnly(bool),
    Case(CaseChange),
    Scope(CaseScope),
    CounterStart(String),
    CounterStep(String),
    CounterPadding(String),
    Stepped(Result<(), Error>),
    Undo,
}

// Dialog

impl BatchRenameDialog {
    pub fn counter(&self) -> Option<Counter> {
        let number = |text: &str| text.trim().parse::<u64>().ok();
        let padding = self
            .counter_padding
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|&padding| padding <= MAX_PADDING)?;
        Some(Counter {
            start: number(&self.counter_start)?,
            step: number(&self.counter_step)?,
            padding,
        })
    }

    pub fn rules(&self) -> Option<RenameRules> {
        Some(RenameRules {
            pattern: self.pattern.clone(),
            find: self.find.clone(),
            replace: self.replace.clone(),
            case_sensitive: self.case_sensitive,
            first_only: self.first_only,
            case: self.case,
            case_scope: self.case_scope,
            counter: self.counter()?,
        })
    }

    pub fn is_busy(&self) -> bool {
        self.run.is_some()
    }

    pub fn can_confirm(&self) -> bool {
        !self.is_busy()
            && self.failure.is_none()
            && self.counter().is_some()
            && self.plan.can_apply()
    }

    pub fn can_undo(&self) -> bool {
        !self.is_busy()
            && self.failure.as_ref().is_some_and(|failure| {
                !failure.done.is_empty() && !(failure.undo && failure.error.is_some())
            })
    }

    fn replan(&mut self, file_system: &dyn hoplix_core::FileSystem) {
        let Some(rules) = self.rules() else {
            return;
        };
        let check = |name: &str| file_system.check_name(name).is_ok();
        self.plan = plan_renames(
            &rules,
            &self.sources,
            &self.parent,
            &self.others,
            self.case_insensitive,
            &check,
        );
    }
}

pub fn is_case_insensitive(tab: &Tab) -> bool {
    tab.is_local() && cfg!(any(windows, target_os = "macos"))
}

fn timestamp(time: std::time::SystemTime) -> Option<Timestamp> {
    local_time::local(time).map(|local| Timestamp {
        year: local.year,
        month: local.month,
        day: local.day,
        hour: local.hour,
        minute: local.minute,
        second: local.second,
    })
}

pub fn can_open(tab: &Tab) -> bool {
    !tab.path.is_empty()
        && tab.state == LoadState::Ready
        && tab.search.is_none()
        && tab.selection.len() >= 2
}

// Messages

impl Hoplix {
    pub(crate) fn update_batch_rename(&mut self, message: BatchRenameMessage) -> Task<Message> {
        if let BatchRenameMessage::Open(id) = message {
            return self.open_batch_rename(id);
        }
        let Some(Dialog::BatchRename(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let editable = dialog.run.is_none() && dialog.failure.is_none();
        match message {
            BatchRenameMessage::Open(_) => {}
            BatchRenameMessage::Stepped(result) => return self.batch_rename_stepped(result),
            BatchRenameMessage::Undo => return self.undo_batch_rename(),
            _ if !editable => {}
            BatchRenameMessage::Pattern(value) => dialog.pattern = value,
            BatchRenameMessage::Insert(placeholder) => {
                dialog.pattern.push_str(placeholder);
            }
            BatchRenameMessage::Find(value) => dialog.find = value,
            BatchRenameMessage::Replace(value) => dialog.replace = value,
            BatchRenameMessage::CaseSensitive(value) => dialog.case_sensitive = value,
            BatchRenameMessage::FirstOnly(value) => dialog.first_only = value,
            BatchRenameMessage::Case(value) => dialog.case = value,
            BatchRenameMessage::Scope(value) => dialog.case_scope = value,
            BatchRenameMessage::CounterStart(value) => dialog.counter_start = value,
            BatchRenameMessage::CounterStep(value) => dialog.counter_step = value,
            BatchRenameMessage::CounterPadding(value) => dialog.counter_padding = value,
        }
        self.replan_batch_rename();
        Task::none()
    }

    fn replan_batch_rename(&mut self) {
        let Some(Dialog::BatchRename(dialog)) = &self.dialog else {
            return;
        };
        let Some(file_system) = self
            .tab_by_id(dialog.tab)
            .map(|tab| Arc::clone(&tab.file_system))
        else {
            return;
        };
        if let Some(Dialog::BatchRename(dialog)) = &mut self.dialog {
            dialog.replan(file_system.as_ref());
        }
    }

    fn open_batch_rename(&mut self, id: Option<TabId>) -> Task<Message> {
        let tab = match id {
            Some(id) => self.tab_by_id(id),
            None => self.focused_tab(),
        };
        let Some(tab) = tab else {
            return Task::none();
        };
        if !can_open(tab) {
            let id = tab.id;
            return if tab.selected_entry().is_some() {
                self.update(Message::Tab(id, crate::app::TabMessage::Rename))
            } else {
                Task::none()
            };
        }
        let mut indices = tab.selection.clone();
        indices.sort_unstable();
        indices.dedup();
        let sources: Vec<RenameSource> = indices
            .iter()
            .filter_map(|&index| tab.entries.get(index))
            .map(|entry| RenameSource {
                name: entry.name.clone(),
                is_directory: entry.is_directory(),
                modified: entry.modified.and_then(timestamp),
            })
            .collect();
        let others = tab
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| indices.binary_search(index).is_err())
            .map(|(_, entry)| entry.name.clone())
            .collect();
        let mut dialog = BatchRenameDialog {
            tab: tab.id,
            directory: tab.path.clone(),
            parent: folder_name(tab.file_system.as_ref(), &tab.path),
            sources,
            others,
            case_insensitive: is_case_insensitive(tab),
            pattern: hoplix_core::DEFAULT_RENAME_PATTERN.to_string(),
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            first_only: false,
            case: CaseChange::Unchanged,
            case_scope: CaseScope::Both,
            counter_start: "1".to_string(),
            counter_step: "1".to_string(),
            counter_padding: "1".to_string(),
            plan: RenamePlan::default(),
            run: None,
            failure: None,
        };
        dialog.replan(tab.file_system.as_ref());
        self.dialog = Some(Dialog::BatchRename(Box::new(dialog)));
        ui::focus_id(PATTERN_INPUT_ID)
    }

    pub(crate) fn confirm_batch_rename(&mut self) -> Task<Message> {
        let Some(Dialog::BatchRename(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        if !dialog.can_confirm() {
            return Task::none();
        }
        let steps = dialog.plan.steps();
        dialog.run = Some(Run {
            steps,
            done: 0,
            undo: false,
            stopping: false,
            names: FolderNames::default(),
        });
        self.next_batch_rename_step()
    }

    pub(crate) fn stop_batch_rename(&mut self) -> bool {
        match &mut self.dialog {
            Some(Dialog::BatchRename(dialog)) => match &mut dialog.run {
                Some(run) => {
                    run.stopping = true;
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    fn next_batch_rename_step(&mut self) -> Task<Message> {
        let Some(Dialog::BatchRename(dialog)) = &self.dialog else {
            return Task::none();
        };
        let Some(run) = &dialog.run else {
            return Task::none();
        };
        let Some(step) = run.steps.get(run.done).cloned() else {
            return self.finish_batch_rename(None);
        };
        let names = run.names.clone();
        if run.stopping {
            return self.finish_batch_rename(None);
        }
        let directory = dialog.directory.clone();
        let Some(file_system) = self
            .tab_by_id(dialog.tab)
            .map(|tab| Arc::clone(&tab.file_system))
        else {
            return Task::none();
        };
        Task::perform(
            async move { apply_step(file_system.as_ref(), &directory, &step, &names).await },
            |result| Message::BatchRename(BatchRenameMessage::Stepped(result)),
        )
    }

    fn batch_rename_stepped(&mut self, result: Result<(), Error>) -> Task<Message> {
        let Some(Dialog::BatchRename(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let Some(run) = &mut dialog.run else {
            return Task::none();
        };
        match result {
            Ok(()) => {
                run.done += 1;
                self.next_batch_rename_step()
            }
            Err(error) => self.finish_batch_rename(Some(error)),
        }
    }

    fn finish_batch_rename(&mut self, error: Option<Error>) -> Task<Message> {
        let Some(Dialog::BatchRename(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        let Some(run) = dialog.run.take() else {
            return Task::none();
        };
        let tab = dialog.tab;
        let done = run.steps[..run.done].to_vec();
        if error.is_none() && run.done == run.steps.len() {
            self.dialog = None;
        } else {
            let done = if run.undo {
                let original = dialog
                    .failure
                    .take()
                    .map(|failure| failure.done)
                    .unwrap_or_default();
                original[..original.len().saturating_sub(run.done)].to_vec()
            } else {
                done.clone()
            };
            dialog.failure = Some(Failure {
                error,
                renamed: current_names(&dialog.plan.rows, &done),
                done,
                undo: run.undo,
            });
        }
        if let Some(tab) = self.tab_mut(tab) {
            for step in &done {
                if let Some(entry) = tab.entries.iter_mut().find(|entry| entry.name == step.from) {
                    entry.name.clone_from(&step.to);
                }
            }
        }
        self.refresh(tab)
    }

    fn undo_batch_rename(&mut self) -> Task<Message> {
        let Some(Dialog::BatchRename(dialog)) = &mut self.dialog else {
            return Task::none();
        };
        if !dialog.can_undo() {
            return Task::none();
        }
        let Some(failure) = &dialog.failure else {
            return Task::none();
        };
        dialog.run = Some(Run {
            steps: undo_steps(&failure.done),
            done: 0,
            undo: true,
            stopping: false,
            names: FolderNames::default(),
        });
        self.next_batch_rename_step()
    }
}
