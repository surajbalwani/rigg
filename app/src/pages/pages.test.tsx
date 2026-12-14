import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { EmptyState, PageHeader } from '../components/Page';
import PlaceholderPage, { PLACEHOLDER_PAGES } from './pages';

describe('PlaceholderPage', () => {
  it('holds copy only for pages that have no real screen yet (Projects)', () => {
    expect(Object.keys(PLACEHOLDER_PAGES)).toEqual(['projects']);
  });

  it('renders the Projects heading and its empty state', () => {
    render(<PlaceholderPage id="projects" />);
    expect(screen.getByRole('heading', { level: 1, name: 'Projects' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 2, name: 'No projects yet' })).toBeInTheDocument();
  });
});

describe('Page components', () => {
  it('PageHeader renders eyebrow, title and description', () => {
    render(<PageHeader eyebrow="Eyebrow" title="Title" description="Desc" />);
    expect(screen.getByRole('heading', { level: 1, name: 'Title' })).toBeInTheDocument();
    expect(screen.getByText('Eyebrow')).toBeInTheDocument();
    expect(screen.getByText('Desc')).toBeInTheDocument();
  });

  it('EmptyState renders title and children', () => {
    render(
      <EmptyState icon={<span>i</span>} title="Nothing">
        Body text
      </EmptyState>,
    );
    expect(screen.getByRole('heading', { level: 2, name: 'Nothing' })).toBeInTheDocument();
    expect(screen.getByText('Body text')).toBeInTheDocument();
  });
});
