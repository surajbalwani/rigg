import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { GlobalToolsReport, UpdatesReport } from '../api/globalTools';
import { makeMissing, makeReport, makeTool, upd } from '../test/builders';
import GlobalTools from './GlobalTools';
import type { Suggestion } from './globalTools/suggestions';

const scan = vi.hoisted(() => vi.fn());
const check = vi.hoisted(() => vi.fn());

vi.mock('../api/globalTools', () => ({ scanGlobalTools: scan, checkGlobalUpdates: check }));

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const TS = makeTool({ id: 'typescript', name: 'TypeScript', package: 'typescript', bin: 'tsc', group: 'utility' });
const NG = makeTool({
  id: 'angular-cli',
  name: 'Angular CLI',
  package: '@angular/cli',
  bin: 'ng',
  group: 'framework',
  version: '22.1.0',
});
const BUN = makeMissing({ id: 'bun', name: 'Bun', package: null, bin: 'bun', group: 'runtime', kind: 'runtime' });
const CHOCO_YARN = makeTool({
  id: 'yarn',
  name: 'Yarn',
  package: 'yarn',
  bin: 'yarn',
  group: 'runtime',
  kind: 'standalone',
  source: 'chocolatey',
  version: '1.22.22',
});
const PLAYWRIGHT = makeTool({
  id: 'playwright',
  name: 'playwright',
  package: 'playwright',
  bin: 'playwright',
  inCatalog: false,
  version: '1.56.1',
});
const NODE = makeTool({
  id: 'node',
  name: 'Node.js',
  package: null,
  bin: 'node',
  group: 'runtime',
  kind: 'runtime',
  source: 'node-installer',
  version: '26.13.1',
});

const REPORT = makeReport([NODE, CHOCO_YARN, BUN, NG, TS, PLAYWRIGHT]);
const UPDATES: UpdatesReport = {
  updates: [upd('@angular/cli', '22.1.0', '22.2.1'), upd('typescript', '5.9.3', '6.0.2')],
  checkedMs: 1,
};

const bodyRows = () => screen.getAllByRole('row').slice(1); // drop the header row
const rowNamed = (name: string) => {
  const r = bodyRows().find((x) => within(x).queryByText(name, { exact: true }));
  if (!r) throw new Error(`no row named ${name}`);
  return r;
};
const tab = (name: RegExp) => screen.getByRole('button', { name });

beforeEach(() => {
  scan.mockReset();
  check.mockReset();
  scan.mockResolvedValue(REPORT);
  check.mockResolvedValue(UPDATES);
});

describe('loading and loaded', () => {
  it('shows a loading skeleton first, with Rescan disabled and tab counts as dashes', async () => {
    const d = deferred<GlobalToolsReport>();
    scan.mockReturnValue(d.promise);
    render(<GlobalTools />);
    expect(screen.getByRole('status', { name: 'Scanning your tools' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rescan' })).toBeDisabled();
    expect(tab(/^All/)).toBeDisabled();
    expect(tab(/^All/)).toHaveTextContent('-');
    expect(screen.getByRole('button', { name: /Add a tool/ })).toBeDisabled();
    expect(screen.queryByText('TypeScript')).not.toBeInTheDocument();
    d.resolve(REPORT);
    expect(await screen.findByText('TypeScript')).toBeInTheDocument();
    expect(screen.queryByRole('status', { name: 'Scanning your tools' })).not.toBeInTheDocument();
  });

  it('renders the environment summary and every row grouped in order', async () => {
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    const env = screen.getByRole('region', { name: 'Environment' });
    expect(within(env).getByText('v26.13.1')).toBeInTheDocument();
    expect(within(env).getByText('Node.js installer')).toBeInTheDocument();
    expect(within(env).getByText('C:\\npm')).toBeInTheDocument();

    const groups = screen.getAllByRole('rowgroup').map((g) => g.getAttribute('aria-label'));
    expect(groups).toEqual(['Runtime & package managers', 'Framework CLIs', 'Dev utilities']);
    expect(bodyRows()).toHaveLength(5); // Bun is not installed, so it is not listed
  });

  it('shows fallbacks when node and the npm prefix are unknown', async () => {
    scan.mockResolvedValue(makeReport([TS], { node: null, npmPrefix: null }));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.getByText('No Node found on PATH')).toBeInTheDocument();
    expect(screen.getByText('Unknown')).toBeInTheDocument();
  });

  it('marks extra globals with "Found on PATH"', async () => {
    render(<GlobalTools />);
    await screen.findByText('playwright');
    expect(within(rowNamed('playwright')).getByText('Found on PATH')).toBeInTheDocument();
  });
});

describe('error state', () => {
  it('shows the message and Retry, which recovers', async () => {
    const user = userEvent.setup();
    scan.mockRejectedValueOnce(new Error('npm is missing'));
    render(<GlobalTools />);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent("Couldn't scan your tools");
    expect(alert).toHaveTextContent('npm is missing');
    expect(screen.queryByRole('region', { name: 'Environment' })).not.toBeInTheDocument();

    await user.click(within(alert).getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('TypeScript')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(scan).toHaveBeenCalledTimes(2);
  });

  it('stringifies non-Error rejections', async () => {
    scan.mockRejectedValueOnce('plain string');
    render(<GlobalTools />);
    expect(await screen.findByRole('alert')).toHaveTextContent('plain string');
  });

  it('does not run the update check when the scan fails', async () => {
    scan.mockRejectedValueOnce(new Error('x'));
    render(<GlobalTools />);
    await screen.findByRole('alert');
    expect(check).not.toHaveBeenCalled();
  });
});

describe('update check', () => {
  it('shows "Checking for updates" then flips pills and counts', async () => {
    const d = deferred<UpdatesReport>();
    check.mockReturnValue(d.promise);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(await screen.findByText(/Checking for updates/)).toBeInTheDocument();
    expect(within(rowNamed('TypeScript')).getByText('Installed')).toBeInTheDocument();
    expect(tab(/^Updates/)).toHaveTextContent('0');

    d.resolve(UPDATES);
    await waitFor(() => expect(within(rowNamed('TypeScript')).getByText('Update available')).toBeInTheDocument());
    expect(screen.queryByText(/Checking for updates/)).not.toBeInTheDocument();
    expect(within(rowNamed('TypeScript')).getByText('6.0.2')).toBeInTheDocument();
    expect(within(rowNamed('Angular CLI')).getByText('Update available')).toBeInTheDocument();
    expect(tab(/^Updates/)).toHaveTextContent('2');
  });

  it('shows an inline note on failure and the page stays usable', async () => {
    const user = userEvent.setup();
    check.mockRejectedValue(new Error('offline'));
    render(<GlobalTools />);
    expect(await screen.findByText(/Couldn't check for updates/)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(within(rowNamed('TypeScript')).getByText('Installed')).toBeInTheDocument();

    await user.click(tab(/^Updates/));
    expect(screen.getByText(/Nothing matches/)).toBeInTheDocument();
  });

  it('counts every row of a shared package in the Updates tab', async () => {
    const npm = makeTool({
      id: 'npm',
      name: 'npm',
      package: 'npm',
      bin: 'npm',
      kind: 'bundled',
      source: 'node-installer',
      group: 'runtime',
    });
    const npx = makeTool({
      id: 'npx',
      name: 'npx',
      package: 'npm',
      bin: 'npx',
      kind: 'bundled',
      source: 'node-installer',
      group: 'runtime',
    });
    scan.mockResolvedValue(makeReport([npm, npx]));
    check.mockResolvedValue({ updates: [upd('npm', '11.8.0', '11.9.0')], checkedMs: 1 });
    render(<GlobalTools />);
    await waitFor(() => expect(tab(/^Updates/)).toHaveTextContent('2'));
  });

  it('outside-rigg tools never show updates', async () => {
    check.mockResolvedValue({ updates: [upd('yarn', '1.22.22', '1.22.23')], checkedMs: 1 });
    render(<GlobalTools />);
    await waitFor(() => expect(check).toHaveBeenCalled());
    await screen.findByText('Yarn');
    expect(within(rowNamed('Yarn')).getByText('Outside rigg')).toBeInTheDocument();
  });
});

describe('filters and search', () => {
  it('has exactly two tabs, All installed and Updates, with counts of installed tools', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await waitFor(() => expect(tab(/^Updates/)).toHaveTextContent('2'));
    const group = screen.getByRole('group', { name: 'Filter' });
    expect(
      within(group)
        .getAllByRole('button')
        .map((b) => b.textContent),
    ).toEqual(['All installed5', 'Updates2']);
    expect(screen.queryByRole('button', { name: /Not installed/ })).not.toBeInTheDocument();
    expect(tab(/^All installed/)).toHaveAttribute('aria-pressed', 'true');

    await user.click(tab(/^Updates/));
    expect(tab(/^Updates/)).toHaveAttribute('aria-pressed', 'true');
    expect(tab(/^All installed/)).toHaveAttribute('aria-pressed', 'false');
    expect(bodyRows().map((r) => r.textContent)).toEqual([
      expect.stringContaining('Angular CLI'),
      expect.stringContaining('TypeScript'),
    ]);

    await user.click(tab(/^All installed/));
    expect(bodyRows()).toHaveLength(5);
  });

  it('never lists a not-installed tool in the main table, in any state', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await waitFor(() => expect(tab(/^Updates/)).toHaveTextContent('2'));
    for (const t of [/^All installed/, /^Updates/]) {
      await user.click(tab(t));
      expect(screen.queryByText('Bun')).not.toBeInTheDocument();
      expect(screen.queryByText('Not installed')).not.toBeInTheDocument();
    }
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'bun');
    expect(screen.queryByText('Bun')).not.toBeInTheDocument();
  });

  it('keeps extra globals (not in the catalog) in the main list', async () => {
    render(<GlobalTools />);
    expect(await screen.findByText('playwright')).toBeInTheDocument();
  });

  it('hides groups with no installed tools', async () => {
    scan.mockResolvedValue(makeReport([TS, NG, makeMissing({ id: 'bun', name: 'Bun', group: 'runtime' })]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.getAllByRole('rowgroup').map((g) => g.getAttribute('aria-label'))).toEqual([
      'Framework CLIs',
      'Dev utilities',
    ]);
  });

  it.each([
    ['name', 'angular', ['Angular CLI']],
    ['package', '@angular/cli', ['Angular CLI']],
    ['bin', 'tsc', ['TypeScript']],
    ['mixed case', 'ANGULAR', ['Angular CLI']],
    ['surrounding spaces', '  tsc  ', ['TypeScript']],
  ])('search by %s narrows rows', async (_label, text, names) => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), text);
    expect(bodyRows()).toHaveLength(names.length);
    for (const n of names) expect(rowNamed(n)).toBeInTheDocument();
  });

  it('search updates the tab counts', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'tsc');
    expect(tab(/^All installed/)).toHaveTextContent('1');
    await user.clear(screen.getByRole('searchbox', { name: 'Search tools' }));
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'bun');
    expect(tab(/^All installed/)).toHaveTextContent('0');
    expect(tab(/^Updates/)).toHaveTextContent('0');
  });

  it('shows the empty state when nothing matches, and recovers when cleared', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    const box = screen.getByRole('searchbox', { name: 'Search tools' });
    await user.type(box, 'zzzz');
    expect(screen.getByText(/Nothing matches/)).toBeInTheDocument();
    expect(screen.queryAllByRole('rowgroup')).toHaveLength(0);
    await user.clear(box);
    expect(screen.queryByText(/Nothing matches/)).not.toBeInTheDocument();
    expect(bodyRows()).toHaveLength(5);
  });

  it('shows the empty state for a filter with no rows (Updates before any update arrives)', async () => {
    const user = userEvent.setup();
    check.mockReturnValue(new Promise(() => {}));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(tab(/^Updates/));
    expect(screen.getByText(/Nothing matches/)).toBeInTheDocument();
  });
});

describe('rescan', () => {
  it('runs the scan and the update check again and resets the update state', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await waitFor(() => expect(within(rowNamed('TypeScript')).getByText('Update available')).toBeInTheDocument());
    check.mockResolvedValue({ updates: [], checkedMs: 1 });

    await user.click(screen.getByRole('button', { name: 'Rescan' }));
    await waitFor(() => expect(scan).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(check).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(within(rowNamed('TypeScript')).getByText('Installed')).toBeInTheDocument());
    expect(tab(/^Updates/)).toHaveTextContent('0');
  });

  it('drops results that arrive after unmount without errors', async () => {
    const d = deferred<GlobalToolsReport>();
    scan.mockReturnValue(d.promise);
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { unmount } = render(<GlobalTools />);
    unmount();
    d.resolve(REPORT);
    await Promise.resolve();
    expect(check).not.toHaveBeenCalled();
    expect(spy).not.toHaveBeenCalled();
  });

  it('a stale update-check result is ignored after Rescan', async () => {
    const user = userEvent.setup();
    const slow = deferred<UpdatesReport>();
    check.mockReset();
    check.mockReturnValueOnce(slow.promise).mockResolvedValue({ updates: [], checkedMs: 1 });
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await waitFor(() => expect(check).toHaveBeenCalledTimes(1));
    await user.click(screen.getByRole('button', { name: 'Rescan' }));
    await waitFor(() => expect(check).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByText(/Checking for updates/)).not.toBeInTheDocument());

    slow.resolve(UPDATES); // belongs to the first run
    await Promise.resolve();
    await Promise.resolve();
    expect(within(rowNamed('TypeScript')).getByText('Installed')).toBeInTheDocument();
    expect(tab(/^Updates/)).toHaveTextContent('0');
  });
});

describe('the PATH table has no fake actions', () => {
  it('has no Action column and no "Update all" button', async () => {
    render(<GlobalTools />);
    await waitFor(() => expect(within(rowNamed('TypeScript')).getByText('Update available')).toBeInTheDocument());
    expect(screen.queryByRole('columnheader', { name: 'Action' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Update all/ })).not.toBeInTheDocument();
  });

  it('rows (update, outside, installed) have no buttons at all', async () => {
    render(<GlobalTools />);
    await waitFor(() => expect(within(rowNamed('TypeScript')).getByText('Update available')).toBeInTheDocument());
    for (const name of ['TypeScript', 'Yarn', 'playwright']) {
      expect(within(rowNamed(name)).queryByRole('button')).not.toBeInTheDocument();
    }
    expect(screen.getByRole('table', { name: 'Global tools' }).querySelectorAll('button')).toHaveLength(0);
  });

  it('bundled tools have no button, just a "Ships with Node" note', async () => {
    const npm = makeTool({
      id: 'npm',
      name: 'npm',
      package: 'npm',
      bin: 'npm',
      kind: 'bundled',
      source: 'node-installer',
      group: 'runtime',
    });
    scan.mockResolvedValue(makeReport([npm]));
    render(<GlobalTools />);
    await screen.findByText('Ships with Node');
    expect(within(rowNamed('npm')).queryByRole('button')).not.toBeInTheDocument();
  });
});

describe('Doctor banner', () => {
  it('is absent when nothing is shadowed', async () => {
    render(<GlobalTools onOpenDoctor={() => {}} />);
    await screen.findByText('TypeScript');
    expect(screen.queryByRole('button', { name: 'Open Doctor' })).not.toBeInTheDocument();
    expect(screen.queryByText(/more than one copy/)).not.toBeInTheDocument();
  });

  it('appears when something is shadowed and its button calls onOpenDoctor', async () => {
    const user = userEvent.setup();
    const onOpenDoctor = vi.fn();
    scan.mockResolvedValue(makeReport([makeTool({ shadowed: ['C:\\other\\tsc.exe'] }), NG]));
    render(<GlobalTools onOpenDoctor={onOpenDoctor} />);
    const banner = await screen.findByText(/has more than one copy/);
    expect(banner).toHaveTextContent('tsc');
    await user.click(screen.getByRole('button', { name: 'Open Doctor' }));
    expect(onOpenDoctor).toHaveBeenCalledTimes(1);
  });

  it('lists several shadowed commands and uses the plural verb', async () => {
    scan.mockResolvedValue(
      makeReport([
        makeTool({ shadowed: ['C:\\a'] }),
        makeTool({ id: 'ng', name: 'Angular CLI', bin: 'ng', shadowed: ['C:\\b'] }),
      ]),
    );
    render(<GlobalTools />);
    const text = await screen.findByText(/have more than one copy/);
    expect(text).toHaveTextContent('tsc, ng have more than one copy');
  });

  it('has no Open Doctor button when no callback is given', async () => {
    scan.mockResolvedValue(makeReport([makeTool({ shadowed: ['C:\\a'] })]));
    render(<GlobalTools />);
    await screen.findByText(/more than one copy/);
    expect(screen.queryByRole('button', { name: 'Open Doctor' })).not.toBeInTheDocument();
  });

  it('shows the shadowed paths in the row note', async () => {
    scan.mockResolvedValue(makeReport([makeTool({ shadowed: ['C:\\other\\tsc.exe'] })]));
    render(<GlobalTools />);
    expect(await screen.findByText('Also found at C:\\other\\tsc.exe')).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it('every button on the loaded page has an accessible name', async () => {
    render(<GlobalTools onOpenDoctor={() => {}} />);
    await screen.findByText('TypeScript');
    for (const b of screen.getAllByRole('button')) expect(b).toHaveAccessibleName();
  });

  it('exposes the table with column headers and a labelled filter group', async () => {
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.getByRole('table', { name: 'Global tools' })).toBeInTheDocument();
    expect(screen.getAllByRole('columnheader').map((h) => h.textContent)).toEqual([
      'Tool',
      'Source',
      'Version',
      'Status',
    ]);
    expect(screen.getByRole('group', { name: 'Filter' })).toBeInTheDocument();
  });
});

const SUGGESTIONS: Suggestion[] = [
  { toolId: 'nx', toolName: 'Nx', projectPath: '~\\code\\web', reason: 'uses `nx` in package.json scripts' },
  { toolId: 'vercel', toolName: 'Vercel CLI', projectPath: '~\\code\\site', reason: 'has a vercel.json' },
];
const NX = makeMissing({ id: 'nx', name: 'Nx', package: 'nx', bin: 'nx', group: 'framework' });
const VERCEL = makeMissing({ id: 'vercel', name: 'Vercel CLI', package: 'vercel', bin: 'vercel', group: 'framework' });
const SUGGEST_REPORT = makeReport([TS, NG, NX, VERCEL]);
const note = () => screen.queryByRole('region', { name: 'Needed by your projects' });
const toggle = (name: RegExp) => screen.getByRole('button', { name });

describe('"Needed by your projects" note', () => {
  beforeEach(() => {
    localStorage.clear();
    scan.mockResolvedValue(SUGGEST_REPORT);
  });
  afterEach(() => vi.restoreAllMocks());

  it('renders nothing at all without suggestions (default and explicit empty)', async () => {
    const { unmount } = render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(note()).not.toBeInTheDocument();
    expect(screen.queryByText(/needed by your projects/i)).not.toBeInTheDocument();
    unmount();
    render(<GlobalTools suggestions={[]} />);
    await screen.findByText('TypeScript');
    expect(note()).not.toBeInTheDocument();
  });

  it('shows one collapsed summary, with a plural count, and nothing while loading', async () => {
    const d = deferred<GlobalToolsReport>();
    scan.mockReturnValue(d.promise);
    render(<GlobalTools suggestions={SUGGESTIONS} />);
    expect(note()).not.toBeInTheDocument();
    d.resolve(SUGGEST_REPORT);
    await screen.findByText('TypeScript');
    expect(within(note()!).getByText('2 tools are needed by your projects')).toBeInTheDocument();
    expect(toggle(/2 tools are needed/)).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('list', { name: 'Tools your projects need' })).not.toBeInTheDocument();
  });

  it('expands to a list naming tool, project and reason, with a Dismiss each and no fake Install', async () => {
    const user = userEvent.setup();
    render(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(toggle(/2 tools are needed/));
    expect(toggle(/2 tools are needed/)).toHaveAttribute('aria-expanded', 'true');
    const items = within(screen.getByRole('list', { name: 'Tools your projects need' })).getAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent('Nx · ~\\code\\web uses nx in package.json scripts');
    expect(items[0].querySelector('code')).toHaveTextContent('nx');
    expect(items[1]).toHaveTextContent('Vercel CLI · ~\\code\\site has a vercel.json');

    // No Node version from rigg in this report: no button, just who can install it.
    expect(within(items[0]).queryByRole('button', { name: /^Install/ })).not.toBeInTheDocument();
    expect(items[0]).toHaveTextContent('Needs a Node version installed by rigg');
    expect(within(items[0]).getByRole('button', { name: 'Dismiss Nx for ~\\code\\web' })).toBeInTheDocument();

    await user.click(toggle(/2 tools are needed/));
    expect(screen.queryByRole('list', { name: 'Tools your projects need' })).not.toBeInTheDocument();
  });

  it('dismissing removes the item, uses the singular, and the last dismissal removes the note', async () => {
    const user = userEvent.setup();
    render(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(toggle(/2 tools are needed/));
    await user.click(screen.getByRole('button', { name: 'Dismiss Nx for ~\\code\\web' }));
    expect(screen.getByText('1 tool is needed by your projects')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Install Nx/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Dismiss Vercel CLI for ~\\code\\site' }));
    expect(note()).not.toBeInTheDocument();
  });

  it('remembers dismissals across a fresh render, per tool and project', async () => {
    const user = userEvent.setup();
    const first = render(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(toggle(/2 tools are needed/));
    await user.click(screen.getByRole('button', { name: 'Dismiss Nx for ~\\code\\web' }));
    first.unmount();

    const other = { ...SUGGESTIONS[0], projectPath: '~\\code\\other' };
    render(<GlobalTools suggestions={[...SUGGESTIONS, other]} />);
    await screen.findByText('TypeScript');
    expect(screen.getByText('2 tools are needed by your projects')).toBeInTheDocument(); // Vercel + Nx in another project
    await user.click(toggle(/2 tools are needed/));
    expect(screen.queryByRole('button', { name: 'Dismiss Nx for ~\\code\\web' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Dismiss Nx for ~\\code\\other' })).toBeInTheDocument();
  });

  it('does not crash when localStorage throws, and dismissal still works for the session', async () => {
    const user = userEvent.setup();
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    render(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(toggle(/2 tools are needed/));
    await user.click(screen.getByRole('button', { name: 'Dismiss Nx for ~\\code\\web' }));
    expect(screen.getByText('1 tool is needed by your projects')).toBeInTheDocument();
  });

  it('skips suggestions for tools that are already installed', async () => {
    render(
      <GlobalTools
        suggestions={[...SUGGESTIONS, { ...SUGGESTIONS[0], toolId: 'typescript', toolName: 'TypeScript' }]}
      />,
    );
    await screen.findByText('TypeScript');
    expect(screen.getByText('2 tools are needed by your projects')).toBeInTheDocument();
  });

  it('is not part of the table or the tab counts', async () => {
    render(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    expect(bodyRows()).toHaveLength(2);
    expect(tab(/^All installed/)).toHaveTextContent('2');
  });
});

describe('"+ Add a tool" drawer', () => {
  const opener = () => screen.getByRole('button', { name: 'Add a tool' });
  const dialog = () => screen.getByRole('dialog', { name: 'Add a tool' });
  const MANY = makeReport([
    TS,
    BUN,
    makeMissing({ id: 'deno', name: 'Deno', package: null, bin: 'deno', group: 'runtime', kind: 'runtime' }),
    NX,
    VERCEL,
    makeMissing({ id: 'tsx', name: 'tsx', package: 'tsx', bin: 'tsx', group: 'utility' }),
  ]);

  it('has no dialog until opened; the header button is enabled once scanned', async () => {
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(opener()).toBeEnabled();
  });

  it('opens a modal dialog with an accessible name, listing only not-installed tools, grouped', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(MANY);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    const d = dialog();
    expect(d).toHaveAttribute('aria-modal', 'true');
    const headings = within(d)
      .getAllByRole('heading', { level: 4 })
      .map((h) => h.textContent);
    expect(
      within(d)
        .getAllByRole('heading', { level: 3 })
        .map((h) => h.textContent),
    ).toEqual(['npm']);
    expect(headings).toEqual(['Runtime & package managers', 'Framework CLIs', 'Dev utilities']);
    for (const n of ['Bun', 'Deno', 'Nx', 'Vercel CLI', 'tsx']) expect(within(d).getByText(n)).toBeInTheDocument();
    expect(within(d).queryByText('TypeScript')).not.toBeInTheDocument();
    // The page behind it still lists only what is installed.
    expect(bodyRows()).toHaveLength(1);
  });

  it('without a rigg Node version there is no Install button, only a muted hint', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(makeReport([TS, NX]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    expect(within(dialog()).queryByRole('button', { name: /Install/ })).not.toBeInTheDocument();
    expect(within(dialog()).getByText('Needs a Node version installed by rigg')).toBeInTheDocument();
  });

  it('an npm-ecosystem runtime that is not an npm package (Bun) has no button and no misleading hint', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(makeReport([TS, BUN], { nodeGlobals: [{ nodeVersion: '24.22.3', packages: [] }] }));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    const row = within(dialog()).getByText('Bun').closest('li')!;
    expect(within(row).queryByRole('button')).not.toBeInTheDocument();
    expect(row).not.toHaveTextContent(/Install|Needs a Node/);
  });

  it('a non-npm tool has no button and names the tool that installs it', async () => {
    const user = userEvent.setup();
    const ripgrep = makeMissing({
      id: 'ripgrep',
      name: 'ripgrep',
      package: 'ripgrep',
      bin: 'rg',
      ecosystem: 'cargo',
      toolchain: 'rust',
    });
    scan.mockResolvedValue(makeReport([TS, ripgrep]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    expect(within(dialog()).queryByRole('button', { name: /Install/ })).not.toBeInTheDocument();
    expect(within(dialog()).getByText('Install with cargo install')).toBeInTheDocument();
  });

  it('search narrows by name, package or command, shows a message when nothing matches, and recovers', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(MANY);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    const box = within(dialog()).getByRole('searchbox', { name: 'Search tools to add' });
    await user.type(box, 'DEN');
    expect(within(dialog()).getByText('Deno')).toBeInTheDocument();
    expect(within(dialog()).queryByText('Bun')).not.toBeInTheDocument();
    expect(within(dialog()).getAllByRole('heading', { level: 3 })).toHaveLength(1);
    await user.clear(box);
    await user.type(box, 'zzzz');
    expect(within(dialog()).getByText(/No tools match/)).toBeInTheDocument();
    await user.clear(box);
    expect(within(dialog()).getByText('Bun')).toBeInTheDocument();
  });

  it('says so when everything in the catalog is already installed', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(makeReport([TS]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    expect(within(dialog()).getByText(/already have everything/i)).toBeInTheDocument();
  });

  it('moves focus into the dialog, and Escape closes it and returns focus to the button', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    expect(dialog().contains(document.activeElement)).toBe(true);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(opener()).toHaveFocus();
  });

  it('the Close button and a click on the backdrop also close it, returning focus', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    await user.click(within(dialog()).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(opener()).toHaveFocus();

    await user.click(opener());
    await user.click(screen.getByTestId('drawer-backdrop'));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(opener()).toHaveFocus();
  });

  it('traps Tab and Shift+Tab inside the dialog', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(makeReport([TS, NX, VERCEL], { nodeGlobals: [{ nodeVersion: '24.22.3', packages: [] }] })); // real Install buttons to tab through
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    const d = dialog();
    const count = within(d).getAllByRole('button').length + 1; // buttons + the search box
    expect(count).toBeGreaterThan(2);
    for (let i = 0; i < count + 2; i++) {
      await user.tab();
      expect(d.contains(document.activeElement)).toBe(true);
    }
    for (let i = 0; i < count + 2; i++) {
      await user.tab({ shift: true });
      expect(d.contains(document.activeElement)).toBe(true);
    }
  });

  it('Tab from outside the dialog pulls focus back in', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.click(opener());
    (document.activeElement as HTMLElement).blur();
    await user.tab();
    expect(dialog().contains(document.activeElement)).toBe(true);
  });

  it('ignores other keys, and Escape while closed does nothing', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.keyboard('{Escape}');
    await user.click(opener());
    await user.keyboard('a');
    expect(dialog()).toBeInTheDocument();
  });

  it('keeps the page search separate from the drawer search', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'tsc');
    await user.click(opener());
    expect(within(dialog()).getByRole('searchbox', { name: 'Search tools to add' })).toHaveValue('');
    expect(within(dialog()).getByText('Bun')).toBeInTheDocument();
  });
});

describe('nothing installed', () => {
  const emptyReport = makeReport([BUN, NX], { node: null, npmPrefix: null });
  const region = () => screen.getByRole('region', { name: 'Nothing installed' });

  beforeEach(() => scan.mockResolvedValue(emptyReport));

  it('shows one calm empty state with an Add button, and no list, tabs, table or suggestions', async () => {
    render(<GlobalTools />);
    expect(await screen.findByText('No global tools found on this PC')).toBeInTheDocument();
    expect(within(region()).getByRole('button', { name: 'Add a tool' })).toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Filter' })).not.toBeInTheDocument();
    expect(screen.queryByText('Bun')).not.toBeInTheDocument();
    expect(screen.queryByText('Nx')).not.toBeInTheDocument();
    expect(screen.queryByText(/Nothing matches/)).not.toBeInTheDocument();
  });

  it('works for a report with no tools at all', async () => {
    scan.mockResolvedValue(makeReport([]));
    render(<GlobalTools />);
    expect(await screen.findByText('No global tools found on this PC')).toBeInTheDocument();
  });

  it('the empty-state button opens the drawer, which is the only place the tools appear', async () => {
    const user = userEvent.setup();
    render(<GlobalTools />);
    await screen.findByText('No global tools found on this PC');
    await user.click(within(region()).getByRole('button', { name: 'Add a tool' }));
    const d = screen.getByRole('dialog', { name: 'Add a tool' });
    expect(within(d).getByText('Bun')).toBeInTheDocument();
    expect(within(d).getByText('Nx')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(within(region()).getByRole('button', { name: 'Add a tool' })).toHaveFocus();
  });

  it('is not shown while loading, on error, or when something is installed', async () => {
    const d = deferred<GlobalToolsReport>();
    scan.mockReturnValue(d.promise);
    const first = render(<GlobalTools />);
    expect(screen.queryByText('No global tools found on this PC')).not.toBeInTheDocument();
    first.unmount();
    scan.mockRejectedValue(new Error('x'));
    const second = render(<GlobalTools />);
    await screen.findByRole('alert');
    expect(screen.queryByText('No global tools found on this PC')).not.toBeInTheDocument();
    second.unmount();
    scan.mockResolvedValue(makeReport([TS, BUN]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.queryByText('No global tools found on this PC')).not.toBeInTheDocument();
  });

  it('a search that matches nothing is "Nothing matches", not the empty state', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(REPORT);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'zzzz');
    expect(screen.getByText(/Nothing matches/)).toBeInTheDocument();
    expect(screen.queryByText('No global tools found on this PC')).not.toBeInTheDocument();
  });
});
