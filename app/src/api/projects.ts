import { invoke, isTauri } from '@tauri-apps/api/core';
import { getFakeProjects } from './fixtures/projects';

// Types mirror docs/api/projects.md exactly. Change the doc first. Errors are a plain sentence.

export interface ProjectFolders {
  folders: string[];
}

export interface Project {
  toolchain: 'node';
  name: string;
  path: string;
  status: 'ready' | 'missing' | 'unset' | 'unclear';
  /** As written, normalized; null when unset. */
  spec: string | null;
  /** The file that says so; may be in a parent folder. */
  file: string | null;
  /** The installed version that runs, when ready. */
  version: string | null;
}

export interface NeededInstall {
  spec: string;
  version: string | null;
  projects: string[];
}

export interface ProjectsReport {
  folders: { path: string; found: boolean }[];
  projects: Project[];
  installs: NeededInstall[];
  truncated: boolean;
}

export async function scanProjects(): Promise<ProjectsReport> {
  if (isTauri()) return invoke('projects_scan');
  return getFakeProjects().scan();
}

/** Opens the folder picker; null when cancelled. */
export async function addProjectFolder(): Promise<ProjectFolders | null> {
  if (isTauri()) return invoke('projects_add_folder');
  return getFakeProjects().addFolder();
}

export async function removeProjectFolder(path: string): Promise<ProjectFolders> {
  if (isTauri()) return invoke('projects_remove_folder', { path });
  return getFakeProjects().removeFolder(path);
}
