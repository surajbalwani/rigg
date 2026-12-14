import type { ReactNode } from 'react';
import { DoctorIcon, HomeIcon, ProjectsIcon, SettingsIcon, ToolsIcon, VersionsIcon } from './Icons';

export type PageId = 'home' | 'toolchains' | 'tools' | 'projects' | 'doctor' | 'settings';

export const NAV: { id: PageId; label: string; icon: ReactNode }[] = [
  { id: 'home', label: 'Home', icon: <HomeIcon /> },
  { id: 'toolchains', label: 'Toolchains', icon: <VersionsIcon /> },
  { id: 'tools', label: 'Global tools', icon: <ToolsIcon /> },
  { id: 'projects', label: 'Projects', icon: <ProjectsIcon /> },
  { id: 'doctor', label: 'Doctor', icon: <DoctorIcon /> },
  { id: 'settings', label: 'Settings', icon: <SettingsIcon /> },
];
