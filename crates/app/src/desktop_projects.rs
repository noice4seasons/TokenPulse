use super::*;
use crate::project_notes_store::save_project_notes;
use native::{clipboard, sticky_note as action};
use tokenpulse_core_domain::{
    config::StickyZOrder,
    dto::{ProjectNotesStateDto, ProjectOpResultDto},
    project_notes::*,
};
impl Desktop {
    fn notes_state(&self) -> ProjectNotesStateDto {
        ProjectNotesStateDto {
            projects: self.projects.projects.clone(),
            revision: self.projects.revision,
            active_id: self.projects.active_id.clone(),
            store_error: self.store_error.clone(),
            sticky_visible: self.state.config.sticky_note.enabled,
        }
    }
    pub(super) fn push_projects(&self) -> AppResult<()> {
        if let Some(d) = self.detail.as_ref().filter(|_| self.ready) {
            d.projects_state(&self.notes_state()).map_err(err)?;
        }
        Ok(())
    }
    pub(super) fn refresh_sticky(&mut self, force: bool) -> AppResult<()> {
        let c = &self.state.config;
        if !c.sticky_note.enabled {
            self.sticky = None;
            return Ok(());
        }
        if self.sticky.is_none() {
            self.sticky = Some(StickyNoteWindow::create(self.hwnd, &c.sticky_note).map_err(err)?);
        }
        self.sticky
            .as_mut()
            .unwrap()
            .update(&self.projects, &c.sticky_note, c.theme, c.language, force)
            .map_err(err)
    }
    fn change_sticky(
        &mut self,
        change: impl FnOnce(&mut tokenpulse_core_domain::config::StickyNoteConfig),
    ) -> AppResult<()> {
        let before = self.state.config.sticky_note.clone();
        change(&mut self.state.config.sticky_note);
        if let Err(e) = self.refresh_sticky(false).and_then(|_| self.persist()) {
            self.state.config.sticky_note = before;
            self.refresh_sticky(false)?;
            return Err(e);
        }
        self.push_projects()
    }
    pub(super) fn set_sticky_visible(&mut self, visible: bool) -> AppResult<()> {
        self.change_sticky(|c| c.enabled = visible)
    }
    fn edit_projects(
        &mut self,
        change: impl FnOnce(&mut ProjectNotesStoreData) -> Result<(), ProjectError>,
    ) -> Result<(), ProjectError> {
        if let Some(e) = &self.store_error {
            return Err(ProjectError::Invalid(e.clone()));
        }
        // An editor or restore tool can change the file while the desktop is running.
        match crate::project_notes_store::load_project_notes(&self.paths.project_notes_path) {
            Ok(disk) if disk != self.projects => {
                self.projects = disk;
                self.refresh_sticky(false)?;
                self.push_projects()?;
                return Err(ProjectError::RevisionConflict);
            }
            Err(e) => {
                self.store_error = Some(e.clone());
                self.push_projects()?;
                return Err(ProjectError::Invalid(e));
            }
            _ => (),
        }
        let mut next = self.projects.clone();
        change(&mut next)?;
        save_project_notes(&self.paths.project_notes_path, &next)?;
        self.projects = next;
        self.refresh_sticky(false)?;
        self.push_projects()?;
        Ok(())
    }
    pub(super) fn project_command(
        &mut self,
        cmd: HostCommand,
        native_import: bool,
    ) -> AppResult<()> {
        let now = now_ms() / 1000;
        let operation = if matches!(cmd, HostCommand::ProjectSave(_)) {
            "save"
        } else {
            "update"
        };
        let result = (|| -> Result<(), ProjectError> {
            match cmd {
                HostCommand::ProjectSave(p) => self.edit_projects(|s| {
                    save_single_project(
                        s,
                        SaveProjectInput {
                            id: p.id,
                            draft: p.input,
                        },
                        p.revision,
                        now,
                    )
                }),
                HostCommand::ProjectDelete(p) => {
                    self.edit_projects(|s| delete_project(s, &p.id, p.revision))
                }
                HostCommand::ProjectsSetActive(p) => {
                    self.edit_projects(|s| set_active_project(s, &p.id))
                }
                HostCommand::ProjectsReorder(p) => {
                    self.edit_projects(|s| reorder_projects(s, &p.ordered_ids, p.revision))
                }
                HostCommand::ProjectsCopyTemplate => Ok(clipboard::write_unicode_text(
                    self.hwnd,
                    PROJECT_NOTE_MARKDOWN_TEMPLATE,
                )?),
                HostCommand::StickyNoteToggle(p) => Ok(self.set_sticky_visible(p.visible)?),
                HostCommand::ProjectsImportClipboard | HostCommand::ProjectsImportText(_) => {
                    let text = match cmd {
                        HostCommand::ProjectsImportText(p) => p.text,
                        _ => clipboard::read_unicode_text(self.hwnd)?,
                    };
                    let drafts = parse_project_notes_input(&text)?;
                    self.edit_projects(|s| apply_imported_drafts(s, drafts, now))?;
                    if native_import && !self.state.config.sticky_note.enabled {
                        self.set_sticky_visible(true)?;
                    }
                    Ok(())
                }
                _ => Err(ProjectError::Invalid("unsupported project command".into())),
            }
        })();
        let ok = result.is_ok();
        let conflict = matches!(result, Err(ProjectError::RevisionConflict));
        let message = result.err().map_or_else(
            || localized_success(self.state.config.language).into(),
            |e| e.to_string(),
        );
        if native_import {
            let c = &self.state.config;
            if self.sticky.is_none() {
                self.sticky =
                    Some(StickyNoteWindow::create(self.hwnd, &c.sticky_note).map_err(err)?);
            }
            let w = self.sticky.as_mut().unwrap();
            w.toast(ok, message.clone()).map_err(err)?;
            let mut surface = c.sticky_note.clone();
            if !surface.enabled {
                surface.z_order = StickyZOrder::AlwaysOnTop;
                surface.collapsed = true;
            }
            w.update(&self.projects, &surface, c.theme, c.language, false)
                .map_err(err)?;
        }
        if let Some(d) = self.detail.as_ref().filter(|_| self.ready) {
            d.project_op_result(
                operation,
                &ProjectOpResultDto {
                    ok,
                    message,
                    conflict,
                    state: self.notes_state(),
                },
            )
            .map_err(err)?;
        }
        Ok(())
    }
    pub(super) fn sticky_action(&mut self, mut id: usize) -> AppResult<()> {
        let Some(window) = &self.sticky else {
            return Ok(());
        };
        if id == action::MENU {
            id = window.popup(&self.projects).map_err(err)?;
        }
        match id {
            action::MANAGE => {
                self.open_detail()?;
                if self.ready {
                    if let Some(d) = &self.detail {
                        d.open_projects_tab().map_err(err)?;
                    }
                } else {
                    self.open_projects = self.detail.is_some();
                }
            }
            action::HIDE => self.set_sticky_visible(false)?,
            action::IMPORT => self.project_command(HostCommand::ProjectsImportClipboard, true)?,
            action::PREV | action::NEXT if !self.projects.projects.is_empty() => self
                .edit_projects(|s| step_active_project(s, if id == action::PREV { -1 } else { 1 }))
                .map_err(err)?,
            action::COLLAPSE => self.change_sticky(|c| c.collapsed = !c.collapsed)?,
            action::BOTTOM | action::TOP => self.change_sticky(|c| {
                c.z_order = if id == action::TOP {
                    StickyZOrder::AlwaysOnTop
                } else {
                    StickyZOrder::DesktopBottom
                }
            })?,
            action::MOVED => {
                self.refresh_sticky(true)?;
                if let Some(w) = &self.sticky {
                    let mut cfg = self.state.config.sticky_note.clone();
                    w.capture_position(&mut cfg).map_err(err)?;
                    self.change_sticky(|c| *c = cfg)?;
                }
            }
            action::RELAYOUT => self.refresh_sticky(true)?,
            action::EXPIRED => {
                self.sticky.as_mut().unwrap().clear_toast();
                self.refresh_sticky(false)?;
            }
            n if n >= action::SELECT => {
                if let Some(p) = self.projects.projects.get(n - action::SELECT) {
                    let id = p.id.clone();
                    self.edit_projects(|s| set_active_project(s, &id))
                        .map_err(err)?;
                }
            }
            n if [45, 60, 75, 90, 100]
                .into_iter()
                .any(|p| n == action::OPACITY + p) =>
            {
                self.change_sticky(|c| c.opacity = (n - action::OPACITY) as f32 / 100.)?
            }
            _ => (),
        }
        Ok(())
    }
}
fn localized_success(lang: Language) -> &'static str {
    if lang == Language::ZhCn {
        "操作成功"
    } else {
        "Done"
    }
}
