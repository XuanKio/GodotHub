#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod archive;
mod catalog;
mod download;
mod engine;
mod jobs;
mod platform;
mod plugins;
mod project;
mod self_update;
mod storage;

use catalog::{Asset, Catalog, CatalogResult, Edition};
use engine::InstalledEngine;
use jobs::{Job, Jobs, Kind, Stage};
use std::{
    io,
    path::{Path, PathBuf},
};
use storage::{EngineRecord, Settings, Store, Theme};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

struct Hub {
    store: Result<Store, String>,
    catalog: Catalog,
    jobs: Jobs,
    godot_data: PathBuf,
    godot_config: PathBuf,
    maintenance: tokio::sync::RwLock<()>,
    plugin_work: tokio::sync::Mutex<()>,
}

impl Hub {
    fn store(&self) -> Result<&Store, String> {
        self.store.as_ref().map_err(Clone::clone)
    }

    fn work_guard(&self) -> Result<tokio::sync::RwLockReadGuard<'_, ()>, String> {
        self.maintenance
            .try_read()
            .map_err(|_| "Godot Hub is applying an update. Try again after it restarts.".into())
    }
}

#[derive(serde::Serialize)]
struct Platform {
    os: &'static str,
    arch: &'static str,
}

#[tauri::command]
fn get_platform() -> Platform {
    Platform {
        os: std::env::consts::OS,
        arch: platform::native_arch(),
    }
}

#[tauri::command]
fn get_settings(hub: State<'_, Hub>) -> Result<Settings, String> {
    Ok(hub.store()?.read(|data| data.settings.clone()))
}

#[tauri::command]
async fn save_settings(hub: State<'_, Hub>, mut settings: Settings) -> Result<Settings, String> {
    let _guard = hub.work_guard()?;
    let store = hub.store()?;
    settings.engine_directory = storage::prepare_directory(&settings.engine_directory)?;
    settings.project_directory = storage::prepare_directory(&settings.project_directory)?;
    store.update(|state| {
        if state
            .engines
            .iter()
            .filter_map(|record| record.managed_directory.as_ref())
            .any(|path| {
                settings.engine_directory.starts_with(path)
                    || settings.project_directory.starts_with(path)
            })
        {
            return Err("Choose folders outside managed Godot installations.".into());
        }
        state.settings = settings.clone();
        Ok(settings)
    })
}

#[tauri::command]
fn list_installed(hub: State<'_, Hub>) -> Result<Vec<InstalledEngine>, String> {
    Ok(engine::list(hub.store()?, &hub.godot_data))
}

#[tauri::command]
async fn list_releases(hub: State<'_, Hub>, force: bool) -> Result<CatalogResult, String> {
    hub.catalog.releases(force).await
}

#[tauri::command]
fn list_jobs(hub: State<'_, Hub>) -> Vec<Job> {
    hub.jobs.all()
}

#[tauri::command]
async fn import_engine(
    hub: State<'_, Hub>,
    executable: PathBuf,
) -> Result<InstalledEngine, String> {
    let _guard = hub.work_guard()?;
    engine::import(hub.store()?, &hub.godot_data, executable).await
}

#[tauri::command]
fn launch_engine(hub: State<'_, Hub>, id: String) -> Result<(), String> {
    let record = engine::get(hub.store()?, &id)?;
    require_executable(&record)?;
    project::launch(&record.executable, &record.tag, None)
        .map_err(|e| {
            format!(
                "Cannot launch Godot from {}: {e}",
                record.executable.display()
            )
        })
}

fn require_executable(record: &EngineRecord) -> Result<(), String> {
    if record.executable.is_file() {
        Ok(())
    } else {
        Err(format!(
            "Godot executable not found at {}. Reinstall or reimport the engine.",
            record.executable.display()
        ))
    }
}

fn executable_directory(record: &EngineRecord) -> Result<&Path, String> {
    record
        .executable
        .parent()
        .ok_or_else(|| "Engine executable has no parent folder.".into())
}

#[tauri::command]
fn reveal_engine(hub: State<'_, Hub>, id: String) -> Result<(), String> {
    let record = engine::get(hub.store()?, &id)?;
    platform::reveal(executable_directory(&record)?)
}

#[tauri::command]
fn open_release_page(app: AppHandle, tag: String) -> Result<(), String> {
    if !engine::valid_tag(&tag) {
        return Err("Invalid Godot release tag.".into());
    }
    app.opener()
        .open_url(
            format!("https://github.com/godotengine/godot-builds/releases/tag/{tag}"),
            None::<&str>,
        )
        .map_err(|e| format!("Cannot open the Godot release page: {e}"))
}

#[tauri::command]
fn open_changelog(app: AppHandle, tag: String, curated: bool) -> Result<(), String> {
    if !engine::valid_tag(&tag) {
        return Err("Invalid Godot release tag.".into());
    }
    let url = if curated {
        format!("https://github.com/godotengine/godot/blob/{tag}/CHANGELOG.md")
    } else {
        let version = tag.strip_suffix("-stable").unwrap_or(&tag);
        format!("https://godotengine.github.io/godot-interactive-changelog/#{version}")
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Cannot open the Godot changelog: {e}"))
}

#[cfg(windows)]
#[tauri::command]
async fn create_engine_shortcut(
    app: AppHandle,
    hub: State<'_, Hub>,
    id: String,
) -> Result<PathBuf, String> {
    let record = engine::get(hub.store()?, &id)?;
    require_executable(&record)?;
    let desktop = app
        .path()
        .desktop_dir()
        .map_err(|e| format!("Cannot locate the Desktop: {e}"))?;
    let title = engine::engine_directory_name(&record.tag, record.edition, &record.arch)?;
    let destination = desktop.join(format!("{title}.lnk"));
    platform::create_shortcut(&record.executable, &destination)?;
    Ok(destination)
}

#[cfg(target_os = "linux")]
#[tauri::command]
fn create_engine_shortcut() -> Result<PathBuf, String> {
    Err("Desktop shortcuts for individual engines are available on Windows.".into())
}

#[tauri::command]
fn set_default_engine(hub: State<'_, Hub>, id: String) -> Result<(), String> {
    let _guard = hub.work_guard()?;
    engine::set_default(hub.store()?, &id)
}

#[tauri::command]
async fn remove_engine(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let hub = app.state::<Hub>();
        let _guard = hub.work_guard()?;
        let store = hub.store()?;
        let record = engine::get(store, &id)?;
        if hub.jobs.is_active(&format!("templates:{id}")) {
            return Err("Wait for this engine's export template installation to finish.".into());
        }
        engine::remove(store, &record)
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn run_project_task<T: Send + 'static>(
    app: AppHandle,
    operation: impl FnOnce(&Store) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let hub = app.state::<Hub>();
        let _guard = hub.work_guard()?;
        operation(hub.store()?)
    })
    .await
    .map_err(|error| format!("Project operation failed: {error}"))?
}

#[tauri::command]
async fn list_projects(app: AppHandle) -> Result<Vec<project::Project>, String> {
    run_project_task(app, |store| Ok(project::list(store))).await
}

#[tauri::command]
async fn create_project(
    app: AppHandle,
    name: String,
    parent_directory: PathBuf,
    engine_id: String,
    template: Option<project::Template>,
    renderer: Option<project::Renderer>,
) -> Result<project::Project, String> {
    run_project_task(app, move |store| {
        project::create(
            store,
            &name,
            &parent_directory,
            engine_id,
            template.unwrap_or_default(),
            renderer,
        )
    })
    .await
}

#[tauri::command]
async fn set_project_favorite(
    app: AppHandle,
    id: String,
    favorite: bool,
) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::set_favorite(store, &id, favorite)).await
}

#[tauri::command]
async fn set_project_hidden(
    app: AppHandle,
    id: String,
    hidden: bool,
) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::set_hidden(store, &id, hidden)).await
}

#[tauri::command]
async fn delete_project(
    app: AppHandle,
    id: String,
    directory: PathBuf,
    remove_missing_entry: bool,
) -> Result<(), String> {
    let hub = app.state::<Hub>();
    let _guard = hub.work_guard()?;
    let _slot = hub.plugin_work.lock().await;
    run_project_task(app.clone(), move |store| {
        project::delete_project(store, &id, &directory, remove_missing_entry)
    })
    .await
}

#[tauri::command]
async fn relocate_project(
    app: AppHandle,
    id: String,
    project_file: PathBuf,
) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::relocate(store, &id, &project_file)).await
}

#[tauri::command]
async fn open_project_repository(app: AppHandle, id: String) -> Result<(), String> {
    let opener = app.clone();
    let url = run_project_task(app, move |store| project::repository_url(store, &id)).await?;
    opener
        .opener()
        .open_url(url, None::<&str>)
        .map_err(|error| format!("Cannot open the repository page: {error}"))
}

#[tauri::command]
async fn import_project(app: AppHandle, project_file: PathBuf) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::import(store, &project_file)).await
}

#[tauri::command]
async fn set_project_engine(
    app: AppHandle,
    id: String,
    engine_id: Option<String>,
) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::set_engine(store, &id, engine_id)).await
}

#[tauri::command]
async fn launch_project(app: AppHandle, id: String) -> Result<project::Project, String> {
    run_project_task(app, move |store| project::open(store, &id)).await
}

#[tauri::command]
async fn reveal_project(app: AppHandle, id: String) -> Result<(), String> {
    run_project_task(app, move |store| project::reveal(store, &id)).await
}

#[tauri::command]
async fn discover_projects(
    app: AppHandle,
    directory: Option<PathBuf>,
) -> Result<project::DiscoveryResult, String> {
    let hub = app.state::<Hub>();
    let godot_data = hub.godot_data.clone();
    let godot_config = hub.godot_config.clone();
    run_project_task(app, move |store| {
        project::discover(store, &godot_data, &godot_config, directory.as_deref())
    })
    .await
}

#[tauri::command]
async fn list_project_plugins(
    app: AppHandle,
    project_id: String,
) -> Result<Vec<plugins::ProjectPlugin>, String> {
    run_project_task(app, move |store| {
        plugins::list(&project::for_plugins(store, &project_id)?.0)
    })
    .await
}

#[tauri::command]
async fn search_plugins(
    app: AppHandle,
    project_id: String,
    query: String,
    page: u32,
) -> Result<plugins::AssetSearch, String> {
    let (_, version) =
        run_project_task(app, move |store| project::for_plugins(store, &project_id)).await?;
    let version = version
        .ok_or("Assign a Godot editor to search the Asset Library for this project's version.")?;
    plugins::search(&query, page, Some(&version)).await
}

#[tauri::command]
async fn install_project_plugins(
    app: AppHandle,
    project_id: String,
    archive_path: PathBuf,
) -> Result<Vec<plugins::ProjectPlugin>, String> {
    let hub = app.state::<Hub>();
    let _guard = hub.work_guard()?;
    let _slot = hub.plugin_work.lock().await;
    run_project_task(app.clone(), move |store| {
        plugins::install_zip(&project::for_plugins(store, &project_id)?.0, &archive_path)
    })
    .await
}

#[tauri::command]
async fn install_library_plugin(
    app: AppHandle,
    project_id: String,
    asset_id: u64,
) -> Result<Vec<plugins::ProjectPlugin>, String> {
    let hub = app.state::<Hub>();
    let _guard = hub.work_guard()?;
    let _slot = hub.plugin_work.lock().await;
    let (directory, _) = run_project_task(app.clone(), move |store| {
        project::for_plugins(store, &project_id)
    })
    .await?;
    plugins::install_library(&directory, asset_id).await
}

#[tauri::command]
async fn install_godot_ai(
    app: AppHandle,
    project_id: String,
) -> Result<Vec<plugins::ProjectPlugin>, String> {
    let hub = app.state::<Hub>();
    let _guard = hub.work_guard()?;
    let _slot = hub.plugin_work.lock().await;
    let (directory, version) = run_project_task(app.clone(), move |store| {
        project::for_plugins(store, &project_id)
    })
    .await?;
    plugins::install_godot_ai(&directory, version.as_deref()).await
}

#[tauri::command]
async fn remove_project_plugin(
    app: AppHandle,
    project_id: String,
    plugin_id: String,
) -> Result<PathBuf, String> {
    let hub = app.state::<Hub>();
    let _guard = hub.work_guard()?;
    let _slot = hub.plugin_work.lock().await;
    run_project_task(app.clone(), move |store| {
        plugins::remove(&project::for_plugins(store, &project_id)?.0, &plugin_id)
    })
    .await
}

#[tauri::command]
fn hub_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
async fn check_app_update(app: AppHandle) -> Result<Option<self_update::AppUpdate>, String> {
    if cfg!(target_os = "linux") {
        return Err("Install the latest Godot Hub package from GitHub Releases.".into());
    }
    self_update::check(&app).await
}

#[tauri::command]
async fn install_app_update(app: AppHandle, version: String) -> Result<bool, String> {
    if cfg!(target_os = "linux") {
        return Err("Install the latest Godot Hub package from GitHub Releases.".into());
    }
    let hub = app.state::<Hub>();
    let Ok(_idle) = hub.maintenance.try_write() else {
        return Ok(false);
    };
    if hub.jobs.has_active() {
        return Ok(false);
    }
    self_update::install(&app, version).await?;
    Ok(true)
}

#[tauri::command]
fn open_hub_releases(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url("https://github.com/XuanKio/GodotHub/releases/latest", None::<&str>)
        .map_err(|e| format!("Cannot open Godot Hub Releases: {e}"))
}

enum Install {
    Engine {
        directory: PathBuf,
        folder: String,
        tag: String,
        edition: Edition,
        arch: String,
    },
    Templates {
        record: EngineRecord,
    },
}

#[tauri::command]
async fn install_engine(
    app: AppHandle,
    hub: State<'_, Hub>,
    tag: String,
    edition: Edition,
    arch: String,
) -> Result<Job, String> {
    let _guard = hub.work_guard()?;
    let folder = engine::engine_directory_name(&tag, edition, &arch)?;
    if !platform::compatible(&arch) {
        return Err(format!("This {arch} build cannot run on this system."));
    }
    let store = hub.store()?;
    let directory = store.read(|state| {
        if state.engines.iter().any(|record| {
            record.managed_directory.is_some() && engine::same_build(record, &tag, edition, &arch)
        }) {
            return Err("This build is already installed by Godot Hub.".to_owned());
        }
        Ok(state.settings.engine_directory.clone())
    })?;
    let release = hub
        .catalog
        .releases(false)
        .await?
        .releases
        .into_iter()
        .find(|release| release.tag == tag)
        .ok_or(
            "This release is absent from the official catalogue. Refresh releases and try again.",
        )?;
    let build = release
        .builds
        .into_iter()
        .find(|build| build.edition == edition && build.arch == arch)
        .ok_or("The selected edition and architecture are unavailable for this Godot release.")?;
    let edition_label = if edition == Edition::Standard {
        "Standard"
    } else {
        ".NET"
    };
    let job = hub.jobs.reserve(
        folder.clone(),
        format!("Godot {tag} · {edition_label} · {arch}"),
        Kind::Engine,
        build.engine.size,
    )?;
    enqueue(
        app,
        &job,
        build.engine,
        Install::Engine {
            directory,
            folder,
            tag,
            edition,
            arch,
        },
    );
    Ok(job)
}

#[tauri::command]
async fn install_templates(app: AppHandle, hub: State<'_, Hub>, id: String) -> Result<Job, String> {
    let _guard = hub.work_guard()?;
    let store = hub.store()?;
    let record = engine::get(store, &id)?;
    require_executable(&record)?;
    if engine::templates_installed(&record, &hub.godot_data) {
        return Err("Export templates are already installed for this engine.".into());
    }
    let release = hub
        .catalog
        .releases(false)
        .await?
        .releases
        .into_iter()
        .find(|release| release.tag == record.tag)
        .ok_or("This version has no matching official release in the catalogue.")?;
    let templates = release
        .builds
        .into_iter()
        .find(|build| build.edition == record.edition && build.arch == record.arch)
        .and_then(|build| build.templates)
        .ok_or("This build has no matching official export templates.")?;
    let job = hub.jobs.reserve(
        format!("templates:{id}"),
        format!("Godot {} export templates", record.tag),
        Kind::Templates,
        templates.size,
    )?;
    enqueue(app, &job, templates, Install::Templates { record });
    Ok(job)
}

fn enqueue(app: AppHandle, job: &Job, asset: Asset, install: Install) {
    let id = job.id.clone();
    tauri::async_runtime::spawn(async move {
        let hub = app.state::<Hub>();
        let _slot = hub.jobs.work_slot.lock().await;
        let result = run_install(&app, &id, asset, install).await;
        hub.jobs.update(&app, &id, |job| match result {
            Ok(()) => job.stage = Stage::Completed,
            Err(error) => {
                job.stage = Stage::Failed;
                job.error = Some(error);
            }
        });
    });
}

async fn run_install(
    app: &AppHandle,
    id: &str,
    asset: Asset,
    install: Install,
) -> Result<(), String> {
    let hub = app.state::<Hub>();
    let root = match &install {
        Install::Engine { directory, .. } => storage::prepare_directory(directory)?,
        Install::Templates { record } => {
            engine::get(hub.store()?, &record.id)?;
            engine::templates_staging_root(record, &hub.godot_data)?
        }
    };
    if let Install::Engine { folder, .. } = &install {
        if root.join(folder).exists() {
            return Err(format!(
                "An engine directory already exists at {}. Move it or change the engine directory.",
                root.join(folder).display()
            ));
        }
    }
    let staging = tempfile::Builder::new()
        .prefix(".godot-hub-staging-")
        .tempdir_in(&root)
        .map_err(|e| format!("Cannot prepare installation in {}: {e}", root.display()))?;
    let archive_path = staging.path().join("asset.zip");
    let payload = staging.path().join("payload");
    hub.jobs
        .update(app, id, |job| job.stage = Stage::Downloading);
    let jobs = &hub.jobs;
    download::fetch(
        &asset,
        &archive_path,
        move |downloaded, total| {
            jobs.update(app, id, |job| {
                job.downloaded = downloaded;
                job.total = total;
            });
        },
        || jobs.update(app, id, |job| job.stage = Stage::Verifying),
    )
    .await?;
    jobs.update(app, id, |job| job.stage = Stage::Extracting);

    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let hub = app.state::<Hub>();
        let store = hub.store()?;
        let result = match install {
            Install::Engine {
                folder,
                tag,
                edition,
                arch,
                ..
            } => {
                let executable = engine::unpack_engine(&archive_path, &payload, &arch)?;
                hub.jobs
                    .update(&app, &id, |job| job.stage = Stage::Installing);
                let record = EngineRecord {
                    id: Uuid::new_v4().to_string(),
                    tag,
                    edition,
                    arch,
                    executable,
                    managed_directory: None,
                    installed_at: jobs::unix_millis(),
                };
                engine::commit_install(store, record, &payload, &root.join(folder))
            }
            Install::Templates { record } => {
                let (payload, version) =
                    engine::unpack_templates(&archive_path, &payload, &record, &asset)?;
                hub.jobs
                    .update(&app, &id, |job| job.stage = Stage::Installing);
                engine::get(store, &record.id)?;
                let destination = engine::templates_destination(&record, &hub.godot_data, &version);
                engine::commit_templates(&payload, &destination, &version, &record)
            }
        };
        drop(staging);
        result
    })
    .await
    .map_err(|e| format!("Installation worker failed: {e}"))?
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let paths = app.path();
            let local_data = paths.app_local_data_dir()?;
            let defaults = Settings {
                engine_directory: local_data.join("engines"),
                project_directory: paths
                    .document_dir()
                    .or_else(|_| paths.home_dir())?
                    .join("Godot Projects"),
                auto_check_updates: true,
                auto_update_hub: cfg!(windows),
                theme: Theme::Dark,
            };
            app.manage(Hub {
                store: Store::open(&paths.app_config_dir()?, defaults),
                catalog: Catalog::new(local_data.join("catalog")).map_err(io::Error::other)?,
                jobs: Jobs::default(),
                godot_data: paths.data_dir()?.join(platform::GODOT_DIRECTORY),
                godot_config: paths.config_dir()?.join(platform::GODOT_DIRECTORY),
                maintenance: tokio::sync::RwLock::new(()),
                plugin_work: tokio::sync::Mutex::new(()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_platform,
            get_settings,
            save_settings,
            list_installed,
            list_releases,
            list_jobs,
            import_engine,
            launch_engine,
            reveal_engine,
            open_release_page,
            open_changelog,
            create_engine_shortcut,
            set_default_engine,
            remove_engine,
            install_engine,
            install_templates,
            list_projects,
            create_project,
            import_project,
            set_project_engine,
            launch_project,
            reveal_project,
            discover_projects,
            set_project_favorite,
            set_project_hidden,
            delete_project,
            relocate_project,
            open_project_repository,
            list_project_plugins,
            search_plugins,
            install_project_plugins,
            install_library_plugin,
            install_godot_ai,
            remove_project_plugin,
            hub_version,
            check_app_update,
            install_app_update,
            open_hub_releases,
        ])
        .run(tauri::generate_context!())
        .expect("Could not run Godot Hub");
}
