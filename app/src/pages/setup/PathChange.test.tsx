import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import PathChange from './PathChange';

describe('PathChange', () => {
  it('keeps the added badge out of the wrapped path text (S3)', () => {
    render(<PathChange from="C:\a" to="C:\rigg\bin;C:\a" fromLabel="Now" toLabel="After" />);
    const after = screen.getByRole('region', { name: 'After' });
    const path = within(after).getByText('C:\\rigg\\bin'); // exact match: the element holds the path and nothing else
    const badge = within(after).getByText('added');
    expect(path).not.toContainElement(badge);
    expect(badge.parentElement).not.toBe(path.parentElement);
    expect(path.closest('li')).toContainElement(badge);
    expect(within(screen.getByRole('region', { name: 'Now' })).queryByText('added')).not.toBeInTheDocument();
  });
});
