//! Project list actions and local folder management.
use super::{
    get, git, inspect, is_project_file, outside_managed_engines, same_path, within_path, Project,
};
use crate::storage::{canonical_path, ProjectRecord, Store};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn edit(
    store: &Store,
    id: &str,
    change: impl FnOnce(&mut ProjectRecord),
) -> Result<Project, String> {
    let record = store.update(|state| {
        let record = state
            .projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or("That project is no longer registered.")?;
        change(record);
        Ok(record.clone())
    })?;
    Ok(Project::from_disk(record))
}

pub fn set_favorite(store: &Store, id: &str, favorite: bool) -> Result<Project, String> {
    edit(store, id, |record| record.favorite = favorite)
}

/// Hidden projects stay registered, so scans do not add them back.
pub fn set_hidden(store: &Store, id: &str, hidden: bool) -> Result<Project, String> {
    edit(store, id, |record| record.hidden = hidden)
}

pub fn delete_project(
    store: &Store,
    id: &str,
    expected_directory: &Path,
    remove_missing_entry: bool,
) -> Result<(), String> {
    let mut trashed = false;
    let result = store.update(|state| {
        let index = state.projects.iter().position(|project| project.id == id)
            .ok_or("That project is no longer registered.")?;
        let record = &state.projects[index];
        if !same_path(&record.directory, expected_directory) {
            return Err("The project location changed. Confirm deletion again.".into());
        }
        if remove_missing_entry {
            match fs::symlink_metadata(&record.project_file) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => return Err("The project file is present or inaccessible. Refresh Projects and try again.".into()),
            }
        } else {
            let directory = &record.directory;
            let metadata = fs::symlink_metadata(directory)
                .map_err(|error| format!("Cannot access the project folder: {error}"))?;
            let actual = canonical_path(directory)
                .map_err(|error| format!("Cannot resolve the project folder: {error}"))?;
            if !metadata.is_dir() || crate::archive::is_filesystem_link(&metadata)
                || !same_path(&actual, directory) || directory.parent().is_none()
            {
                return Err("Choose a regular project folder at its original location.".into());
            }
            let project_file = canonical_path(&record.project_file)
                .map_err(|error| format!("Cannot locate the project file: {error}"))?;
            if !is_project_file(&project_file) || !same_path(&project_file, &record.project_file)
                || !project_file.parent().is_some_and(|parent| same_path(parent, directory))
            {
                return Err("The project file no longer belongs to this folder.".into());
            }
            inspect(&project_file)?;
            outside_managed_engines(state, directory)?;
            let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(PathBuf::from);
            let shared_folder = home.as_ref().into_iter()
                .chain([&state.settings.engine_directory, &state.settings.project_directory])
                .chain(state.engines.iter().map(|engine| &engine.executable))
                .any(|path| within_path(path, directory));
            let other_project = state.projects.iter().enumerate().any(|(other, project)| {
                other != index && within_path(&project.directory, directory)
            });
            if shared_folder || other_project {
                return Err("This folder contains another Hub project or a shared location. Delete individual project folders instead.".into());
            }
            crate::platform::trash_project(directory)?;
            match fs::symlink_metadata(directory) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Ok(_) => return Err("The project folder is still present. Close it in Godot and try again.".into()),
                Err(error) => return Err(format!("Cannot verify that the project moved to Trash: {error}")),
            }
            trashed = true;
        }
        state.projects.remove(index);
        Ok(())
    });
    result.map_err(|error| {
        if trashed {
            format!("The folder was moved to Trash, but Hub could not save the project list: {error}")
        } else {
            error
        }
    })
}

/// Points an existing entry at the project's new location, keeping its editor and favourite.
pub fn relocate(store: &Store, id: &str, path: &Path) -> Result<Project, String> {
    if !path.is_absolute() || !is_project_file(path) {
        return Err("Choose the project's project.godot or engine.cfg file.".into());
    }
    let directory = path.parent().ok_or("The project file has no parent folder.")?;
    let directory = canonical_path(directory)
        .map_err(|error| format!("Cannot locate {}: {error}", directory.display()))?;
    let project_file = directory.join(path.file_name().expect("validated project file name"));
    let actual_file = canonical_path(&project_file)
        .map_err(|error| format!("Cannot locate {}: {error}", project_file.display()))?;
    let info = inspect(&project_file)?;
    let record = store.update(|state| {
        outside_managed_engines(state, &directory)?;
        outside_managed_engines(state, &actual_file)?;
        if let Some(other) = state
            .projects
            .iter()
            .find(|project| project.id != id && same_path(&project.project_file, &project_file))
        {
            return Err(format!(
                "That folder is already in Hub as {}. Hide one of the entries instead.",
                other.name
            ));
        }
        let record = state
            .projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or("That project is no longer registered.")?;
        record.directory = directory;
        record.project_file = project_file;
        info.apply(record);
        Ok(record.clone())
    })?;
    Ok(Project::from_disk(record))
}

/// Web page of the project's `origin` remote, read again from disk rather than trusted from the UI.
pub fn repository_url(store: &Store, id: &str) -> Result<String, String> {
    let record = get(store, id)?;
    git::inspect(&record.directory)
        .and_then(|info| info.repository_url)
        .ok_or_else(|| "This project has no GitHub, GitLab or other web remote named origin.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Settings, Theme};

    fn setup_delete_fixture(root: &Path) -> (Store, PathBuf, String) {
        let settings = Settings {
            engine_directory: root.join("engines"),
            project_directory: root.join("projects"),
            auto_check_updates: false,
            auto_update_hub: false,
            theme: Theme::Dark,
        };
        let store = Store::open(&root.join("config"), settings).unwrap();
        let directory = root.join("Project To Delete");
        fs::create_dir(&directory).unwrap();
        let file = directory.join("project.godot");
        fs::write(&file, "config_version=5\n").unwrap();
        let project = super::super::import(&store, &file).unwrap();
        (store, project.record.directory, project.record.id)
    }

    #[test]
    fn rejects_changed_location_and_never_trashes_a_nested_registered_project() {
        let root = tempfile::tempdir().unwrap();
        let (store, directory, id) = setup_delete_fixture(root.path());
        let nested = directory.join("Nested");
        fs::create_dir(&nested).unwrap();
        let nested_file = nested.join("project.godot");
        fs::write(&nested_file, "config_version=5\n").unwrap();
        super::super::import(&store, &nested_file).unwrap();

        assert!(delete_project(&store, &id, &nested, false).is_err());
        assert!(delete_project(&store, &id, &directory, false).is_err());
        assert!(delete_project(&store, &id, &directory, true).is_err());
        assert!(nested_file.is_file());
        assert_eq!(super::super::list(&store).len(), 2);
    }

    #[test]
    fn removes_a_missing_entry_without_trashing_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let (store, directory, id) = setup_delete_fixture(root.path());
        fs::rename(directory.join("project.godot"), directory.join("renamed.cfg")).unwrap();

        delete_project(&store, &id, &directory, true).unwrap();
        assert!(directory.join("renamed.cfg").is_file());
        assert!(super::super::list(&store).is_empty());
    }

    #[test]
    #[ignore = "requires a usable desktop Recycle Bin or Trash"]
    fn moves_a_temporary_project_to_system_trash() {
        let root = tempfile::tempdir().unwrap();
        let (store, directory, id) = setup_delete_fixture(root.path());

        delete_project(&store, &id, &directory, false).unwrap();
        assert!(!directory.exists());
        assert!(super::super::list(&store).is_empty());
    }

    #[test]
    fn favourites_hides_and_relocates_without_losing_the_entry() {
        let root = tempfile::tempdir().unwrap();
        let settings = Settings {
            engine_directory: root.path().join("engines"),
            project_directory: root.path().join("projects"),
            auto_check_updates: false,
            auto_update_hub: false,
            theme: Theme::Dark,
        };
        let store = Store::open(&root.path().join("config"), settings).unwrap();
        let old = root.path().join("old");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("project.godot"), "config_version=5\n[application]\nconfig/name=\"Moved\"\n").unwrap();
        let first = super::super::import(&store, &old.join("project.godot")).unwrap();
        let id = first.record.id.clone();
        let other_dir = root.path().join("other");
        fs::create_dir(&other_dir).unwrap();
        fs::write(other_dir.join("project.godot"), "config_version=5\n").unwrap();
        let other = super::super::import(&store, &other_dir.join("project.godot")).unwrap();

        assert!(set_favorite(&store, &id, true).unwrap().record.favorite);
        assert_eq!(super::super::list(&store)[0].record.id, id);

        let new = root.path().join("new");
        fs::rename(&old, &new).unwrap();
        assert!(super::super::list(&store)[0].missing);
        assert!(relocate(&store, &id, &other_dir.join("project.godot")).is_err());
        let moved = relocate(&store, &id, &new.join("project.godot")).unwrap();
        assert!(!moved.missing);
        assert!(moved.record.favorite);
        assert_eq!(moved.record.id, id);

        assert!(set_hidden(&store, &other.record.id, true).unwrap().record.hidden);
        let result =
            super::super::discover(&store, root.path(), root.path(), Some(root.path())).unwrap();
        assert_eq!(result.added_count(), 0);
        assert!(repository_url(&store, &id).is_err());
    }
}
