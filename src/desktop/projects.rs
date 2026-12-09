//! Local GPUI workspace roots and project registry.
use crate::{engine::config, sys::DirBuilderExt, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, DirBuilder},
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize, Serialize)]
pub struct Project {
    pub folder: PathBuf,
    pub details: Option<ProjectDetails>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ProjectDetails {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub memory_scope: MemoryScope,
}

#[derive(Clone, Copy, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    #[default]
    Project,
    Global,
}

impl Project {
    fn linked(folder: PathBuf) -> Self {
        Self {
            folder,
            details: None,
        }
    }

    pub fn name(&self) -> std::borrow::Cow<'_, str> {
        match &self.details {
            Some(details) => std::borrow::Cow::Borrowed(&details.name),
            None => self
                .folder
                .file_name()
                .unwrap_or(self.folder.as_os_str())
                .to_string_lossy(),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Named(Project),
    Linked(PathBuf),
}

pub fn project_list(launch_folder: &Path) -> Result<Vec<Project>> {
    project_list_at(&crate::paths::home()?, launch_folder)
}

fn project_list_at(home: &Path, launch_folder: &Path) -> Result<Vec<Project>> {
    let launch_entry = project_entry(home, launch_folder);
    let implicit_project = !is_standalone(home, launch_folder);
    let entries = match fs::read_dir(home.join("desktop-projects")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(implicit_project
                .then(|| Project::linked(launch_folder.to_owned()))
                .into_iter()
                .collect());
        }
        Err(error) => return Err(error.into()),
    };
    let mut projects = Vec::new();
    let mut launch_removed = false;
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        match serde_json::from_slice::<Option<Entry>>(&fs::read(&path)?)? {
            Some(Entry::Named(project)) if project.folder.is_absolute() => projects.push(project),
            Some(Entry::Linked(folder)) if folder.is_absolute() => {
                projects.push(Project::linked(folder))
            }
            None if path == launch_entry => launch_removed = true,
            _ => {}
        }
    }
    if implicit_project
        && !launch_removed
        && !projects
            .iter()
            .any(|project| project.folder == launch_folder)
    {
        projects.push(Project::linked(launch_folder.to_owned()));
    }
    projects.sort_by(|left, right| {
        left.name()
            .cmp(&right.name())
            .then(left.folder.cmp(&right.folder))
    });
    Ok(projects)
}

/// A stable workspace for chats outside projects, without using the launch folder.
pub fn standalone_workspace() -> Result<PathBuf> {
    standalone_at(&crate::paths::home()?)
}

fn standalone_at(home: &Path) -> Result<PathBuf> {
    let root = managed_root(home)?;
    let folder = root.join("chats");
    DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&folder)?;
    if !fs::symlink_metadata(&folder)?.is_dir() {
        return Err("The chat workspace must be a local directory.".into());
    }
    Ok(folder)
}

/// Creates a named project with a dedicated workspace and memory index.
pub fn create_project(name: &str, description: &str, memory_scope: MemoryScope) -> Result<Project> {
    create_at(&crate::paths::home()?, name, description, memory_scope)
}

fn create_at(
    home: &Path,
    name: &str,
    description: &str,
    memory_scope: MemoryScope,
) -> Result<Project> {
    let name = name.trim();
    let description = description.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err("Enter a project name between 1 and 100 characters.".into());
    }
    if description.len() > 3000
        || description
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(
            "The project description is too long or contains unsupported characters.".into(),
        );
    }
    let root = managed_root(home)?;
    let folder = root.join(format!("project-{:032x}", config::unique()));
    DirBuilder::new().mode(0o700).create(&folder)?;
    let project = Project {
        folder,
        details: Some(ProjectDetails {
            name: name.to_owned(),
            description: description.to_owned(),
            memory_scope,
        }),
    };
    let store = (|| -> Result<()> {
        crate::memory::seed_project(home, &project.folder, name, description)?;
        config::atomic(
            &project_entry(home, &project.folder),
            &serde_json::to_vec(&project)?,
        )
    })();
    if let Err(error) = store {
        let _ = fs::remove_dir(&project.folder);
        return Err(error);
    }
    Ok(project)
}

pub fn set_project_memory_scope(folder: &Path, scope: MemoryScope) -> Result<()> {
    set_scope_at(&crate::paths::home()?, folder, scope)
}

fn set_scope_at(home: &Path, folder: &Path, scope: MemoryScope) -> Result<()> {
    let path = project_entry(home, folder);
    let mut project: Project = serde_json::from_slice(&fs::read(&path)?)?;
    let details = project
        .details
        .as_mut()
        .filter(|_| project.folder == folder)
        .ok_or("Only named Hibi projects have a memory mode.")?;
    details.memory_scope = scope;
    config::atomic(&path, &serde_json::to_vec(&project)?)
}

pub(crate) fn memory_scope(home: &Path, folder: &Path) -> Option<MemoryScope> {
    let parent = folder.parent()?;
    if parent.file_name()? != "desktop-workspaces"
        || !folder.file_name()?.to_str()?.starts_with("project-")
        || home
            .join("desktop-workspaces")
            .canonicalize()
            .ok()?
            .as_path()
            != parent
    {
        return None;
    }
    fs::read(project_entry(home, folder))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Project>(&bytes).ok())
        .filter(|project| project.folder == folder)
        .and_then(|project| project.details.map(|details| details.memory_scope))
        .or(Some(MemoryScope::Project))
}

fn is_standalone(home: &Path, folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| name == "chats")
        && home
            .join("desktop-workspaces")
            .canonicalize()
            .ok()
            .as_deref()
            == folder.parent()
}

fn managed_root(home: &Path) -> Result<PathBuf> {
    let root = home.join("desktop-workspaces");
    DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&root)?;
    if !fs::symlink_metadata(&root)?.is_dir() {
        return Err("The desktop workspace directory must be local.".into());
    }
    Ok(root.canonicalize()?)
}

/// Removes a project from the list while retaining its sessions and memory.
pub fn remove_project_folder(folder: &Path) -> Result<()> {
    // Remember removal even when this is the implicit launch folder.
    config::atomic(&project_entry(&crate::paths::home()?, folder), b"null")
}

fn project_entry(home: &Path, folder: &Path) -> PathBuf {
    let hash = crate::sha256_hex(folder.as_os_str().as_encoded_bytes());
    home.join("desktop-projects").join(format!("{hash}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_and_standalone_chats_keep_distinct_scope_and_preserve_legacy_folders() {
        let root = std::env::temp_dir().join(format!("hibi-projects-test-{:x}", config::unique()));
        fs::create_dir(&root).unwrap();
        let home = root.join("profile");
        let launch = root.join("launch");
        fs::create_dir(&launch).unwrap();
        let home = {
            fs::create_dir(&home).unwrap();
            home.canonicalize().unwrap()
        };
        let launch = launch.canonicalize().unwrap();
        let standalone = standalone_at(&home).unwrap();
        let first = create_at(
            &home,
            "Research",
            "First project scope",
            MemoryScope::Project,
        )
        .unwrap();
        let second = create_at(
            &home,
            "Research",
            "Second project scope",
            MemoryScope::Project,
        )
        .unwrap();
        assert_ne!(first.folder, second.folder);
        assert_ne!(first.folder, standalone);
        assert_eq!(standalone_at(&home).unwrap(), standalone);
        assert!(!project_list_at(&home, &standalone)
            .unwrap()
            .iter()
            .any(|project| project.folder == standalone));
        fs::write(
            home.join("memory/global/MEMORY.md"),
            "Shared profile memory",
        )
        .unwrap();
        let first_memory = crate::memory::context(&home, &first.folder);
        assert!(first_memory.contains("First project scope"));
        assert!(!first_memory.contains("Second project scope"));
        assert!(!first_memory.contains("Shared profile memory"));
        set_scope_at(&home, &first.folder, MemoryScope::Global).unwrap();
        let switched = crate::memory::context(&home, &first.folder);
        assert!(switched.contains("Shared profile memory"));
        assert!(!switched.contains("First project scope"));
        assert_eq!(
            memory_scope(&home, &second.folder),
            Some(MemoryScope::Project)
        );
        assert!(!crate::memory::context(&home, &standalone).contains("First project scope"));
        config::atomic(
            &project_entry(&home, &launch),
            &serde_json::to_vec(&launch).unwrap(),
        )
        .unwrap();
        let saved = project_list_at(&home, &launch).unwrap();
        assert_eq!(saved.len(), 3);
        assert!(saved
            .iter()
            .any(|project| project.folder == launch && project.details.is_none()));
        assert!(saved
            .iter()
            .any(|project| project.folder == first.folder && project.name() == "Research"));
        config::atomic(&project_entry(&home, &first.folder), b"null").unwrap();
        assert_eq!(project_list_at(&home, &launch).unwrap().len(), 2);
        assert!(crate::memory::context(&home, &first.folder).contains("First project scope"));
        assert!(create_at(&home, "  ", "", MemoryScope::Project).is_err());
        assert!(create_at(&home, "Valid", &"x".repeat(3001), MemoryScope::Project).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
