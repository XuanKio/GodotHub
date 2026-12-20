import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, Box, CheckCircle, CircleAlert, Download, FolderKanban, LoaderCircle, Monitor, Puzzle, Settings2, X } from "lucide-react";
import { architectureLabels, isActive } from "./api";
import { useHub } from "./useHub";
import { useAppUpdater } from "./useAppUpdater";
import { Downloads } from "./views/Downloads";
import { Installs } from "./views/Installs";
import type { InstallsTab } from "./views/Installs";
import { Projects } from "./views/Projects";
import { Plugins } from "./views/Plugins";
import { Settings } from "./views/Settings";

const navigation = [
  { name: "Projects", id: "projects", icon: FolderKanban },
  { name: "Installs", id: "installs", icon: Box },
  { name: "Plugins", id: "plugins", icon: Puzzle },
  { name: "Downloads", id: "downloads", icon: Download },
  { name: "Settings", id: "settings", icon: Settings2 },
] as const;

type View = typeof navigation[number]["id"];

export function App() {
  const [view, setView] = useState<View>("projects");
  const [installsTab, setInstallsTab] = useState<InstallsTab>("installed");
  const main = useRef<HTMLElement>(null);
  const hub = useHub();
  const { loadInstalled } = hub;
  const activeCount = hub.jobs.filter(isActive).length;
  const windows = hub.platform?.os === "windows";
  const updater = useAppUpdater(windows && hub.settings.data?.autoUpdateHub, activeCount > 0);
  const applyingAppUpdate = updater.stage === "downloading" || updater.stage === "installing";

  useEffect(() => {
    main.current?.scrollTo(0, 0);
  }, [view, installsTab]);

  useEffect(() => {
    if (view === "installs") void loadInstalled(false);
  }, [view, loadInstalled]);

  function browseReleases() {
    setInstallsTab("browse");
    setView("installs");
  }

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <img src="/hub-icon.png" alt="" width={40} height={40} />
          <div><strong>Godot Hub</strong><span>Projects &amp; engines</span></div>
        </div>
        <nav aria-label="Main navigation" className="navigation">
          {navigation.map(({ name, id, icon: Icon }) => (
            <button key={id} type="button" aria-label={id === "downloads" && activeCount ? `Downloads, ${activeCount} active` : name} title={name} aria-current={view === id ? "page" : undefined} onClick={() => setView(id)}>
              <Icon size={19} strokeWidth={1.8} aria-hidden="true" />
              <span>{name}</span>
              {id === "downloads" && activeCount > 0 && <span className="nav-count" aria-label={`${activeCount} active downloads`}>{activeCount}</span>}
            </button>
          ))}
        </nav>
        <div className="sidebar-footer">
          {applyingAppUpdate ? <LoaderCircle className="spin" size={16} aria-hidden="true" /> : <Monitor size={16} aria-hidden="true" />}
          {applyingAppUpdate ? <span role="status">Updating Godot Hub…</span> : <span>
            {hub.platform && `${windows ? "Windows" : "Linux"} · ${architectureLabels[hub.platform.arch]}`}
            {updater.version && `${hub.platform ? " · " : ""}${updater.version}`}
          </span>}
        </div>
      </aside>
      <main className="main-surface" ref={main}>
        <div hidden={view !== "installs"}>
          <Installs hub={hub} tab={installsTab} setTab={setInstallsTab} />
        </div>
        {view === "downloads" && <Downloads hub={hub} onBrowse={browseReleases} />}
        {view === "settings" && <Settings hub={hub} updater={updater} />}
        {view === "plugins" && <Plugins hub={hub} onProjects={() => setView("projects")} />}
        {view === "projects" && <Projects hub={hub} onBrowse={browseReleases} />}
      </main>
      {hub.notice && (
        <div className={`toast toast-${hub.notice.type}`} role={hub.notice.type === "error" ? "alert" : "status"}>
          {hub.notice.type === "error" ? <CircleAlert size={20} /> : <CheckCircle size={20} />}
          <div>
            <p>{hub.notice.message}</p>
            {hub.notice.action && (
              <button type="button" className="text-button" onClick={() => {
                if (hub.notice?.action === "updates") {
                  setInstallsTab("updates");
                  setView("installs");
                } else {
                  setView("downloads");
                }
                hub.setNotice(null);
              }}>
                {hub.notice.action === "updates" ? "View updates" : "View downloads"} <ArrowUpRight size={15} />
              </button>
            )}
          </div>
          <button type="button" className="button icon-button ghost small" aria-label="Dismiss notification" onClick={() => hub.setNotice(null)}><X size={16} /></button>
        </div>
      )}
    </div>
  );
}
