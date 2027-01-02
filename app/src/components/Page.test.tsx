import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PageHeader } from './Page';

describe('PageHeader', () => {
  it('renders eyebrow, title and description', () => {
    render(<PageHeader eyebrow="Eyebrow" title="Title" description="Desc" />);
    expect(screen.getByRole('heading', { level: 1, name: 'Title' })).toBeInTheDocument();
    expect(screen.getByText('Eyebrow')).toBeInTheDocument();
    expect(screen.getByText('Desc')).toBeInTheDocument();
  });
});
