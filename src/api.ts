import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type Edition = "standard" | "dotnet";
export type Architecture = "x64" | "arm64" | "x86";
export type Channel = "stable" | "beta" | "rc" | "dev";
export type Theme = "dark" | "light";

export interface Platform {
  os: "windows" | "linux";
  arch: Architecture;
}

export interface Settings {
  engineDirectory: string;
  projectDirectory: string;
  autoCheckUpdates: boolean;
  autoUpdateHub: boolean;
  theme: Theme;
}

export interface InstalledEngine {
  id: string;
  tag: string;
  edition: Edition;
  arch: string;
  executable: string;
  managed: boolean;
  isDefault: boolean;
  templatesInstalled: boolean;
  assignedProjects: number;
  installedAt: number;
  available: boolean;
}

export type ProjectTemplate = "empty" | "twoD" | "threeD" | "ui";
export type ProjectRenderer = "forwardPlus" | "mobile" | "compatibility" | "gles3" | "gles2";

export interface ProjectGit {
  branch: string | null;
  detached: boolean;
  repositoryUrl: string | null;
}

export interface Project {
  id: string;
  name: string;
  directory: string;
  projectFile: string;
  engineId: string | null;
  addedAt: number;
  lastOpenedAt: number | null;
  godotMajor: number | null;
  godotMinor: number | null;
  requiresDotnet: boolean;
  favorite: boolean;
  hidden: boolean;
  engineTag: string | null;
  engineEdition: Edition | null;
  missing: boolean;
  git: ProjectGit | null;
}

export interface ProjectDiscovery {
  projects: Project[];
  added: number;
  limited: boolean;
}

export interface ProjectPlugin {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  directory: string;
  managed: boolean;
}

export interface LibraryPlugin {
  id: number;
  title: string;
  author: string;
  version: string;
  category: string;
  license: string;
}

export interface AssetSearch {
  assets: LibraryPlugin[];
  page: number;
  pageCount: number;
}

export interface AppUpdate {
  currentVersion: string;
  version: string;
  notes: string | null;
  publishedAt: string | null;
}

export interface AppUpdateProgress {
  downloaded: number;
  total: number | null;
  stage: "downloading" | "installing";
}

export interface Asset {
  name: string;
  url: string;
  size: number;
  digest?: string | null;
  checksumUrl?: string | null;
}

export interface Build {
  edition: Edition;
  arch: Architecture;
  engine: Asset;
  templates?: Asset | null;
}

export interface Release {
  tag: string;
  channel: Channel;
  notes: string;
  publishedAt: string;
  url: string;
  builds: Build[];
}

export interface Catalogue {
  releases: Release[];
  stale: boolean;
  warning?: string | null;
}

export type Stage = "queued" | "downloading" | "verifying" | "extracting" |
  "installing" | "completed" | "failed";

export interface Job {
  id: string;
  label: string;
  kind: "engine" | "templates";
  stage: Stage;
  downloaded: number;
  total: number;
  error?: string | null;
  startedAt: number;
}

export const api = {
  settings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  platform: () => invoke<Platform>("get_platform"),
  installed: () => invoke<InstalledEngine[]>("list_installed"),
  releases: (force: boolean) => invoke<Catalogue>("list_releases", { force }),
  jobs: () => invoke<Job[]>("list_jobs"),
  install: (tag: string, edition: Edition, arch: Architecture) =>
    invoke<Job>("install_engine", { tag, edition, arch }),
  templates: (id: string) => invoke<Job>("install_templates", { id }),
  importEngine: (executable: string) =>
    invoke<InstalledEngine>("import_engine", { executable }),
  launch: (id: string) => invoke<void>("launch_engine", { id }),
  remove: (id: string) => invoke<void>("remove_engine", { id }),
  setDefault: (id: string) => invoke<void>("set_default_engine", { id }),
  shortcut: (id: string) => invoke<string>("create_engine_shortcut", { id }),
  reveal: (id: string) => invoke<void>("reveal_engine", { id }),
  openRelease: (tag: string) => invoke<void>("open_release_page", { tag }),
  openChangelog: (tag: string, curated: boolean) => invoke<void>("open_changelog", { tag, curated }),
  projects: () => invoke<Project[]>("list_projects"),
  createProject: (name: string, parentDirectory: string, engineId: string, template: ProjectTemplate, renderer: ProjectRenderer | null) =>
    invoke<Project>("create_project", { name, parentDirectory, engineId, template, renderer }),
  setProjectFavorite: (id: string, favorite: boolean) => invoke<Project>("set_project_favorite", { id, favorite }),
  setProjectHidden: (id: string, hidden: boolean) => invoke<Project>("set_project_hidden", { id, hidden }),
  deleteProject: (project: Project) => invoke<void>("delete_project", {
    id: project.id, directory: project.directory, removeMissingEntry: project.missing,
  }),
  relocateProject: (id: string, projectFile: string) => invoke<Project>("relocate_project", { id, projectFile }),
  openProjectRepository: (id: string) => invoke<void>("open_project_repository", { id }),
  importProject: (projectFile: string) => invoke<Project>("import_project", { projectFile }),
  setProjectEngine: (id: string, engineId: string | null) =>
    invoke<Project>("set_project_engine", { id, engineId }),
  launchProject: (id: string) => invoke<Project>("launch_project", { id }),
  revealProject: (id: string) => invoke<void>("reveal_project", { id }),
  discoverProjects: (directory?: string) => invoke<ProjectDiscovery>("discover_projects", { directory: directory ?? null }),
  projectPlugins: (projectId: string) => invoke<ProjectPlugin[]>("list_project_plugins", { projectId }),
  installProjectPlugins: (projectId: string, archivePath: string) =>
    invoke<ProjectPlugin[]>("install_project_plugins", { projectId, archivePath }),
  installGodotAi: (projectId: string) => invoke<ProjectPlugin[]>("install_godot_ai", { projectId }),
  searchPlugins: (projectId: string, query: string, page: number) =>
    invoke<AssetSearch>("search_plugins", { projectId, query, page }),
  installLibraryPlugin: (projectId: string, assetId: number) =>
    invoke<ProjectPlugin[]>("install_library_plugin", { projectId, assetId }),
  removeProjectPlugin: (projectId: string, pluginId: string) =>
    invoke<string>("remove_project_plugin", { projectId, pluginId }),
  hubVersion: () => invoke<string>("hub_version"),
  checkAppUpdate: () => invoke<AppUpdate | null>("check_app_update"),
  installAppUpdate: (version: string) => invoke<boolean>("install_app_update", { version }),
  openHubReleases: () => invoke<void>("open_hub_releases"),
  pickPluginArchive: () => open({ title: "Choose a Godot plugin ZIP", multiple: false, filters: [{ name: "ZIP archive", extensions: ["zip"] }] }),
  pickEngine: (os: Platform["os"] | undefined) => open({
    title: "Select the Godot editor executable",
    multiple: false,
    filters: os === "windows" ? [{ name: "Windows executable", extensions: ["exe"] }] : undefined,
  }),
  pickProject: (defaultPath?: string) => open({
    title: "Select project.godot or engine.cfg",
    defaultPath,
    multiple: false,
    filters: [{ name: "Godot project files", extensions: ["godot", "cfg"] }],
  }),
  pickDirectory: (title: string, defaultPath: string) => open({
    title,
    defaultPath,
    directory: true,
    multiple: false,
  }),
};

export const editionLabels: Record<Edition, string> = {
  standard: "Standard",
  dotnet: ".NET",
};

export const architectureLabels: Record<string, string> = {
  x64: "x64",
  arm64: "ARM64",
  x86: "x86",
};

export const channelLabels: Record<Channel, string> = {
  stable: "Stable",
  beta: "Beta",
  rc: "RC",
  dev: "Dev",
};

export function isActive(job: Job) {
  return job.stage !== "completed" && job.stage !== "failed";
}

export function formatSize(bytes: number) {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

export function formatDate(date: string | number) {
  const value = new Date(date);
  if (Number.isNaN(value.getTime())) return "";
  return new Intl.DateTimeFormat(undefined, { dateStyle: "medium" }).format(value);
}

export function errorMessage(error: unknown) {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  if (error && typeof error === "object" && "message" in error && typeof error.message === "string") {
    return error.message;
  }
  return "The operation could not be completed.";
}
