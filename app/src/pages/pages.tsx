import type { ReactNode } from 'react';
import { ProjectsIcon } from '../components/Icons';
import { EmptyState, PageHeader } from '../components/Page';

interface PageContent {
  eyebrow: string;
  title: string;
  description: string;
  empty: string;
  body: string;
  icon: ReactNode;
}

/** Copy for the pages that have no real screen yet. Remove an entry when its page lands. */
export const PLACEHOLDER_PAGES = {
  projects: {
    eyebrow: 'Workspaces',
    title: 'Projects',
    description: 'Pin the right runtime for each project.',
    empty: 'No projects yet',
    body: 'Projects will detect version files in your folders and keep each project on the runtime it expects.',
    icon: <ProjectsIcon />,
  },
} satisfies Record<string, PageContent>;

export type PlaceholderPageId = keyof typeof PLACEHOLDER_PAGES;

export default function PlaceholderPage({ id }: { id: PlaceholderPageId }) {
  const c = PLACEHOLDER_PAGES[id];
  return (
    <>
      <PageHeader eyebrow={c.eyebrow} title={c.title} description={c.description} />
      <EmptyState icon={c.icon} title={c.empty}>
        {c.body}
      </EmptyState>
    </>
  );
}
