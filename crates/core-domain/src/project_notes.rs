use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fmt};

#[path = "project_notes_input.rs"]
mod input;
pub use input::parse_project_notes_input;
pub const PROJECT_NOTE_MARKDOWN_TEMPLATE: &str = "项目: TokenPulse\n状态: 进行中\n进度: 65%\n当前进展: 已完成初稿\n下一步: 验证桌面体验\n备注: 等待反馈";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectStatus {
    #[default]
    Active,
    Review,
    Blocked,
    Paused,
    Done,
}
impl ProjectStatus {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_lowercase().as_str() {
            "进行中" | "active" | "in progress" | "进行" => Self::Active,
            "待验证" | "review" | "in review" | "待审核" => Self::Review,
            "阻塞" | "blocked" | "受阻" => Self::Blocked,
            "暂停" | "paused" | "已暂停" => Self::Paused,
            "已收尾" | "done" | "已完成" | "completed" => Self::Done,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNote {
    pub id: String,
    pub name: String,
    pub status: ProjectStatus,
    pub progress: Option<u8>,
    pub current_summary: String,
    pub next_steps: Vec<String>,
    pub note: Option<String>,
    pub updated_at: i64,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDraft {
    pub name: String,
    pub status: ProjectStatus,
    pub progress: Option<u8>,
    pub current_summary: String,
    pub next_steps: Vec<String>,
    pub note: Option<String>,
}
impl ProjectDraft {
    fn finish(self, id: String, updated_at: i64) -> ProjectNote {
        ProjectNote {
            id,
            updated_at,
            name: self.name.trim().into(),
            status: self.status,
            progress: self.progress,
            current_summary: self.current_summary,
            next_steps: self.next_steps,
            note: self.note,
        }
    }
    fn validate(&self) -> Result<(), String> {
        validate_fields(
            &self.name,
            self.progress,
            &self.current_summary,
            &self.next_steps,
            self.note.as_deref(),
        )
    }
}
fn validate_fields(
    name: &str,
    progress: Option<u8>,
    current: &str,
    next: &[String],
    note: Option<&str>,
) -> Result<(), String> {
    if name.trim().is_empty() || name.trim().chars().count() > 80 {
        return Err("name: expected 1–80 characters".into());
    }
    if progress.is_some_and(|p| p > 100) {
        return Err("progress: expected 0–100".into());
    }
    if current.chars().count() > 400 {
        return Err("current_summary: exceeds 400 characters".into());
    }
    if !(1..=3).contains(&next.len())
        || next
            .iter()
            .any(|s| s.trim().is_empty() || s.chars().count() > 160)
    {
        return Err("next_steps: expected 1–3 nonempty steps of at most 160 characters".into());
    }
    if note.is_some_and(|s| s.chars().count() > 160) {
        return Err("note: exceeds 160 characters".into());
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectNotesStoreData {
    pub schema_version: u32,
    pub revision: u64,
    pub active_id: Option<String>,
    pub projects: Vec<ProjectNote>,
}
impl Default for ProjectNotesStoreData {
    fn default() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            active_id: None,
            projects: Vec::new(),
        }
    }
}
fn key(s: &str) -> String {
    s.trim().to_lowercase()
}
impl ProjectNotesStoreData {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("schema_version: unsupported version".into());
        }
        if self.projects.len() > 100 {
            return Err("projects: maximum is 100".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for (i, p) in self.projects.iter().enumerate() {
            validate_fields(
                &p.name,
                p.progress,
                &p.current_summary,
                &p.next_steps,
                p.note.as_deref(),
            )
            .map_err(|e| format!("project {}: {e}", i + 1))?;
            if p.id.trim().is_empty() || p.id.len() > 128 || !ids.insert(&p.id) {
                return Err("id: empty, oversized or duplicate".into());
            }
            if !names.insert(key(&p.name)) {
                return Err("name: duplicate".into());
            }
        }
        if self
            .active_id
            .as_ref()
            .map_or(!ids.is_empty(), |id| !ids.contains(id))
        {
            return Err("active_id: missing project".into());
        }
        Ok(())
    }
    fn allocate(&self) -> String {
        for suffix in 0.. {
            let id = format!("p-{}-{suffix}", self.revision);
            if self.projects.iter().all(|p| p.id != id) {
                return id;
            }
        }
        unreachable!()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectError {
    RevisionConflict,
    Invalid(String),
}
impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RevisionConflict => f.write_str("RevisionConflict"),
            Self::Invalid(e) => f.write_str(e),
        }
    }
}
impl From<String> for ProjectError {
    fn from(s: String) -> Self {
        Self::Invalid(s)
    }
}
type Store = ProjectNotesStoreData;
type Change = Result<(), ProjectError>;
fn transaction(
    s: &mut Store,
    expected: Option<u64>,
    change: impl FnOnce(&mut Store) -> Result<(), String>,
) -> Change {
    if expected.is_some_and(|r| r != s.revision) {
        return Err(ProjectError::RevisionConflict);
    }
    let mut next = s.clone();
    change(&mut next)?;
    next.validate()?;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| "revision overflow".to_owned())?;
    *s = next;
    Ok(())
}
pub fn apply_imported_drafts(s: &mut Store, drafts: Vec<ProjectDraft>, now_unix: i64) -> Change {
    transaction(s, None, |s| {
        if drafts.is_empty() {
            return Err("projects: empty import".into());
        }
        for (i, d) in drafts.into_iter().enumerate() {
            d.validate()
                .map_err(|e| format!("project {}: {e}", i + 1))?;
            let idx = s.projects.iter().position(|p| key(&p.name) == key(&d.name));
            let id = idx.map_or_else(|| s.allocate(), |i| s.projects[i].id.clone());
            s.active_id = Some(id.clone());
            let p = d.finish(id, now_unix);
            match idx {
                Some(i) => s.projects[i] = p,
                None => s.projects.push(p),
            }
            if s.projects.len() > 100 {
                return Err("projects: maximum is 100".into());
            }
        }
        Ok(())
    })
}
pub struct SaveProjectInput {
    pub id: Option<String>,
    pub draft: ProjectDraft,
}
pub fn save_single_project(
    s: &mut Store,
    project: SaveProjectInput,
    expected_revision: u64,
    now_unix: i64,
) -> Change {
    let SaveProjectInput { id, draft: input } = project;
    let id = id.as_deref();
    transaction(s, Some(expected_revision), |s| {
        input.validate()?;
        if let Some(id) = id {
            let p = s
                .projects
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("id: unknown project")?;
            *p = input.finish(id.into(), now_unix);
        } else {
            let id = s.allocate();
            s.active_id = Some(id.clone());
            s.projects.push(input.finish(id, now_unix));
        }
        Ok(())
    })
}
pub fn delete_project(s: &mut Store, id: &str, expected_revision: u64) -> Change {
    transaction(s, Some(expected_revision), |s| {
        let i = s
            .projects
            .iter()
            .position(|p| p.id == id)
            .ok_or("id: unknown project")?;
        s.projects.remove(i);
        if s.active_id.as_deref() == Some(id) {
            s.active_id = s
                .projects
                .get(i)
                .or_else(|| s.projects.last())
                .map(|p| p.id.clone());
        }
        Ok(())
    })
}
pub fn reorder_projects(s: &mut Store, ordered_ids: &[String], expected_revision: u64) -> Change {
    transaction(s, Some(expected_revision), |s| {
        if ordered_ids.len() != s.projects.len() {
            return Err("ordered_ids: incomplete permutation".into());
        }
        let mut ordered = Vec::new();
        for id in ordered_ids {
            let i = s
                .projects
                .iter()
                .position(|p| &p.id == id)
                .ok_or("ordered_ids: duplicate or unknown ID")?;
            ordered.push(s.projects.remove(i));
        }
        s.projects = ordered;
        Ok(())
    })
}
pub fn set_active_project(s: &mut Store, id: &str) -> Change {
    transaction(s, None, |s| {
        s.active_id = Some(id.into());
        Ok(())
    })
}
pub fn step_active_project(s: &mut Store, delta: i32) -> Change {
    let Some(i) = s
        .projects
        .iter()
        .position(|p| Some(&p.id) == s.active_id.as_ref())
    else {
        return Ok(());
    };
    let idx = (i as i64 + i64::from(delta)).rem_euclid(s.projects.len() as i64) as usize;
    let id = s.projects[idx].id.clone();
    set_active_project(s, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(name: &str) -> ProjectDraft {
        ProjectDraft {
            name: name.into(),
            next_steps: vec!["ship".into()],
            ..Default::default()
        }
    }
    #[test]
    fn full_store_upsert_and_overflow_rollback() {
        let mut store = Store::default();
        let drafts = (0..100).map(|i|sample(&format!("Project {i}"))).collect();
        apply_imported_drafts(&mut store,drafts,1).unwrap();
        let previous_id=store.projects[7].id.clone();
        apply_imported_drafts(&mut store,vec![sample(" PROJECT 7 ")],2).unwrap();
        assert_eq!(store.active_id.as_ref(),Some(&previous_id));
        assert_eq!(store.projects[7].updated_at,2);
        let before=store.clone();
        assert!(apply_imported_drafts(&mut store,vec![sample("Project 7"),sample("Extra")],3).is_err());
        assert_eq!(store,before);
        step_active_project(&mut store,-8).unwrap();
        assert_eq!(store.active_id.as_ref(),Some(&store.projects[99].id));
    }
    #[test]
    fn formats_and_template() {
        assert_eq!(PROJECT_NOTE_MARKDOWN_TEMPLATE.lines().count(), 6);
        let plain = parse_project_notes_input(PROJECT_NOTE_MARKDOWN_TEMPLATE).unwrap();
        let fenced = format!(
            "\u{feff}```markdown\r\n{}\r\n```",
            PROJECT_NOTE_MARKDOWN_TEMPLATE.replace('\n', "\r\n")
        );
        assert_eq!(parse_project_notes_input(&fenced).unwrap(), plain);
        let obj = r#"{"title":"TokenPulse","state":"active","percent":"65%","summary":"已完成初稿","nextSteps":["验证桌面体验"],"remark":"等待反馈"}"#;
        for raw in [
            obj.into(),
            format!("[{obj}]"),
            format!("{{\"projects\":[{obj}]}}"),
        ] {
            assert_eq!(parse_project_notes_input(&raw).unwrap(), plain);
        }
        for (zh, en) in [
            ("进行中", "Active"),
            ("待验证", "Review"),
            ("阻塞", "Blocked"),
            ("暂停", "Paused"),
            ("已收尾", "Done"),
        ] {
            let raw=format!("## 项目甲\n**状态**：{zh}\n下一步推进：\n1、完成\n• 验证\n---\nproject: Two\nstatus: {en}\nnext_steps: ship");
            let p = parse_project_notes_input(&raw).unwrap();
            assert_eq!(p.len(), 2);
            assert_eq!(p[0].status, p[1].status);
            assert_eq!(p[0].next_steps, ["完成", "验证"]);
        }
    }
    #[test]
    fn limits_and_atomic_changes() {
        let mut s = Store::default();
        apply_imported_drafts(&mut s, vec![sample("a"), sample("B"), sample(" A ")], 1).unwrap();
        let ids = s.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(s.active_id.as_ref(), Some(&ids[0]));
        assert_eq!(s.projects[0].name, "A");
        let before = s.clone();
        assert!(save_single_project(
            &mut s,
            SaveProjectInput {
                id: Some(ids[1].clone()),
                draft: sample("a")
            },
            1,
            3
        )
        .is_err());
        assert_eq!(
            delete_project(&mut s, &ids[0], 0),
            Err(ProjectError::RevisionConflict)
        );
        assert!(reorder_projects(&mut s, &[ids[0].clone(), ids[0].clone()], 1).is_err());
        let bad = ProjectDraft {
            progress: Some(101),
            ..sample("bad")
        };
        assert!(apply_imported_drafts(&mut s, vec![sample("c"), bad], 2).is_err());
        assert_eq!(s, before);
        reorder_projects(&mut s, &[ids[1].clone(), ids[0].clone()], 1).unwrap();
        delete_project(&mut s, &ids[0], 2).unwrap();
        assert_eq!(s.active_id.as_ref(), Some(&ids[1]));
        delete_project(&mut s, &ids[1], 3).unwrap();
        assert_eq!(s.active_id, None);
        assert!(parse_project_notes_input(&"x".repeat(65537)).is_err());
        for progress in ["-1", "101", "5.2"] {
            assert!(parse_project_notes_input(&format!(
                "name: A\nnext: act\nprogress: {progress}"
            ))
            .unwrap_err()
            .contains("progress"));
        }
    }
    #[test]
    fn old_config_and_float_equivalence() {
        use crate::config::*;
        let config: AppConfig = serde_json::from_str(r#"{"theme":"Light"}"#).unwrap();
        assert_eq!(config.sticky_note, StickyNoteConfig::default());
        let a = StickyNoteConfig {
            opacity: f32::NAN,
            offset_dip_x: Some(-0.0),
            ..Default::default()
        };
        assert_eq!(a, a);
        assert_eq!(
            a,
            StickyNoteConfig {
                opacity: f32::from_bits(0xffc00001),
                offset_dip_x: Some(0.),
                ..a.clone()
            }
        );
    }
}
