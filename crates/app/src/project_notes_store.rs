use crate::config_store::atomic_write;
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
};
use tokenpulse_core_domain::project_notes::ProjectNotesStoreData;

const LIMIT: usize = 2 * 1024 * 1024;
pub fn load_project_notes(path: &Path) -> Result<ProjectNotesStoreData, String> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(ProjectNotesStoreData::default()),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > LIMIT {
        return Err("project-notes.json exceeds 2 MiB".into());
    }
    let store: ProjectNotesStoreData =
        serde_json::from_slice(&bytes).map_err(|e| format!("project-notes.json: {e}"))?;
    store.validate()?;
    Ok(store)
}
pub fn save_project_notes(path: &Path, store: &ProjectNotesStoreData) -> Result<(), String> {
    store.validate()?;
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    if bytes.len() > LIMIT {
        return Err("project-notes.json exceeds 2 MiB".into());
    }
    atomic_write(path, &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn corrupt_store_and_atomic_failure_preserve_original() {
        let dir = std::env::temp_dir().join(format!("notes-atomic-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("project-notes.json");
        for data in [
            b"bad json".as_slice(),
            br#"{"schema_version":8,"revision":0,"active_id":null,"projects":[]}"#,
        ] {
            fs::write(&path, data).unwrap();
            assert!(load_project_notes(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), data);
        }
        assert!(
            save_project_notes(&dir.join("missing").join("notes"), &Default::default()).is_err()
        );
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(save_project_notes(&path, &Default::default()).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
