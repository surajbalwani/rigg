import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { TODAY, ctx, makeIssue, makePin, makeReport, ready, renderWithToolchains } from '../test/toolchains';
import { FakeMove, resetFakeMove } from '../api/fixtures/move';
import { FakeSetup, resetFakeSetup } from '../api/fixtures/setup';
import { MoveProvider } from '../state/move';
import { SetupProvider } from '../state/setup';
import Home from './Home';
import { DISMISSED_KEY, DISMISSED_NEEDED_KEY } from './toolchains/model';

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

const home = (value = ready(fixtureToolchains), props: Partial<Parameters<typeof Home>[0]> = {}) =>
  renderWithToolchains(<Home onOpenToolchain={() => {}} now={TODAY} {...props} />, value);

const cards = () => within(screen.getByRole('list', { name: 'Toolchains' })).getAllByRole('listitem');

describe('Home with the fixture', () => {
  it('has the page heading', () => {
    home();
    expect(screen.getByRole('heading', { level: 1, name: 'Your tools' })).toBeInTheDocument();
  });

  it('shows a card for each present toolchain, ordered by project pins then name', () => {
    home();
    expect(cards().map((c) => within(c).getByText(/^(Node\.js|\.NET SDK|Python|Rust)$/).textContent)).toEqual([
      'Node.js',
      '.NET SDK',
      'Python',
      'Rust',
    ]);
  });

  it('each card shows logo, name, management state, active version, source, lifecycle label and install count', () => {
    home();
    const node = cards()[0];
    expect(within(node).getByText('Node.js')).toBeInTheDocument();
    expect(within(node).getByText('Managed by rigg')).toBeInTheDocument();
    expect(within(node).getByText('24.22.3')).toBeInTheDocument();
    expect(within(node).getByText('rigg · also 26.13.1 from Node.js installer')).toBeInTheDocument();
    expect(within(node).getByText('Maintenance until Apr 2028')).toBeInTheDocument();
    expect(within(node).getByText('4 installed')).toBeInTheDocument();
    expect(node.querySelector('svg path')).not.toBeNull();
    expect(within(node).getByTestId('life-bar').style.width).toMatch(/^\d+%$/);
  });

  it('the other cards read like the mockup', () => {
    home();
    const [, dotnet, python, rust] = cards();
    expect(within(dotnet).getByText('SDK 10.0.401')).toBeInTheDocument();
    expect(within(dotnet).getByText('Detected · read-only')).toBeInTheDocument();
    expect(within(dotnet).getByText('Active support until May 2028')).toBeInTheDocument();
    expect(within(python).getByText('python.org · also 3.14.7 from uv')).toBeInTheDocument();
    expect(within(python).getByText('Security fixes only until Oct 2028')).toBeInTheDocument();
    expect(within(rust).getByText('Managed by rustup')).toBeInTheDocument();
    expect(within(rust).getByText('1.100.0')).toBeInTheDocument();
    expect(within(rust).getByText('No lifecycle data')).toBeInTheDocument();
  });

  it('never shows a Java, Go, Bun or Deno card, and offers no install tiles', () => {
    home();
    const list = screen.getByRole('list', { name: 'Toolchains' });
    for (const n of ['Java', 'Go', 'Bun', 'Deno']) expect(within(list).queryByText(n)).not.toBeInTheDocument();
    expect(within(list).queryByText(/not installed/i)).not.toBeInTheDocument();
    for (const n of ['Java', 'Go', 'Deno']) expect(screen.queryByText(n)).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('clicking a card opens that toolchain', async () => {
    const onOpenToolchain = vi.fn();
    home(ready(fixtureToolchains), { onOpenToolchain });
    await userEvent.setup().click(cards()[2].querySelector('button')!);
    expect(onOpenToolchain).toHaveBeenCalledWith('python');
  });

  it('a card is a real button with an accessible name', () => {
    home();
    for (const c of cards()) expect(within(c).getByRole('button')).toHaveAccessibleName();
  });

  it('defaults "today" to the current time when not given', () => {
    renderWithToolchains(<Home onOpenToolchain={() => {}} />, ready(fixtureToolchains));
    expect(cards()).toHaveLength(4);
  });
});

const tab = (name: string) => screen.getByRole('tab', { name });
const group = (name: string) => screen.getByRole('region', { name });
const row = (name: string) => screen.getByText(name, { selector: 'p' }).closest('li')!;

describe('Installed and Browse', () => {
  it('opens on Installed, and the tabs switch with a click or the arrow keys', async () => {
    const user = userEvent.setup();
    home();
    expect(tab('Installed')).toHaveAttribute('aria-selected', 'true');
    await user.click(tab('Browse'));
    expect(tab('Browse')).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('list', { name: 'Toolchains' })).not.toBeInTheDocument();
    await user.keyboard('{ArrowLeft}');
    expect(tab('Installed')).toHaveFocus();
    expect(cards()).toHaveLength(4);
    await user.keyboard('{ArrowLeft}');
    expect(tab('Browse')).toHaveFocus();
  });

  it('lists every toolchain once: what the app installs first, then the rest', () => {
    home(ready(makeReport()), { browse: true });
    const names = (name: string) =>
      within(group(name))
        .getAllByRole('listitem')
        .map((li) => li.querySelector('p')!.textContent);
    expect(names('Install with rigg')).toEqual(['Node.js']);
    expect(names('Install it yourself for now')).toEqual(['.NET SDK', 'Python', 'Java', 'Go', 'Rust', 'Bun', 'Deno']);
  });

  it('Install opens the install dialog', async () => {
    home(ready(makeReport()), { browse: true });
    await userEvent.setup().click(within(row('Node.js')).getByRole('button', { name: 'Install Node.js' }));
    expect(screen.getByRole('dialog', { name: 'Install Node.js' })).toBeInTheDocument();
  });

  it('what is already here says so instead of how to install it; Node.js can still get another version', () => {
    home(ready(makeReport({ node: {}, python: {} })), { browse: true });
    expect(row('Python')).toHaveTextContent('Installed');
    expect(within(row('Python')).queryByRole('button')).not.toBeInTheDocument();
    expect(row('Node.js')).toHaveTextContent('Installed');
    expect(within(row('Node.js')).getByRole('button')).toBeInTheDocument();
  });

  it('How to install opens the steps in the row, one row at a time', async () => {
    const user = userEvent.setup();
    const open = vi.spyOn(window, 'open').mockReturnValue(null);
    home(ready(makeReport()), { browse: true });
    const how = within(row('Go')).getByRole('button', { name: 'How to install Go' });
    expect(how).toHaveAttribute('aria-expanded', 'false');
    await user.click(how);
    expect(how).toHaveAttribute('aria-expanded', 'true');
    expect(row('Go')).toHaveTextContent('winget install --id GoLang.Go -e');
    await user.click(within(row('Go')).getByRole('button', { name: 'Open the download page' }));
    expect(open).toHaveBeenCalledTimes(1);
    await user.click(within(row('Rust')).getByRole('button', { name: 'How to install Rust' }));
    expect(how).toHaveAttribute('aria-expanded', 'false');
    await user.click(within(row('Rust')).getByRole('button', { name: 'How to install Rust' }));
    expect(screen.queryByText(/^winget/)).not.toBeInTheDocument();
  });

  it('a download page that does not open says why', async () => {
    vi.spyOn(window, 'open').mockImplementation(() => {
      throw new Error('no browser');
    });
    const user = userEvent.setup();
    home(ready(makeReport()), { browse: 'go' });
    await user.click(screen.getByRole('button', { name: 'Open the download page' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('no browser');
  });

  it('Rescan calls rescan', async () => {
    const rescan = vi.fn();
    home(ready(fixtureToolchains, { rescan }));
    await userEvent.setup().click(screen.getByRole('button', { name: 'Rescan' }));
    expect(rescan).toHaveBeenCalledTimes(1);
  });

  it('Rescan is disabled and busy while scanning, but the cards stay', () => {
    home(ready(fixtureToolchains, { scanning: true }));
    expect(screen.getByRole('button', { name: 'Rescan' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Rescan' })).toHaveAttribute('aria-busy', 'true');
    expect(cards()).toHaveLength(4);
  });
});

describe('Needs attention', () => {
  const panel = () => screen.getByRole('region', { name: 'Needs attention' });
  const titles = () =>
    within(panel())
      .getAllByRole('listitem')
      .map((li) => li.querySelector('p')!.textContent);

  it('lists issues from the fixture, errors first (ties keep toolchain order)', () => {
    home();
    expect(titles()).toEqual([
      'Error: Node 20 reached end of life',
      'Error: .NET 8 reached end of life on 10 November',
      'Warning: Python is installed from two sources',
      'Info: Node 26.13.1 is installed outside rigg',
    ]);
  });

  it('shows the fix hint when there is one', () => {
    home();
    expect(within(panel()).getByText('Move the project to Node 24.')).toBeInTheDocument();
  });

  it('sorts error, warn, info regardless of report order', () => {
    const r = makeReport({
      node: {
        issues: [
          makeIssue({ id: 'i', severity: 'info', title: 'I' }),
          makeIssue({ id: 'w', severity: 'warn', title: 'W' }),
          makeIssue({ id: 'e', severity: 'error', title: 'E' }),
        ],
      },
    });
    home(ready(r));
    expect(titles()).toEqual(['Error: E', 'Warning: W', 'Info: I']);
  });

  it('hides info issues of absent toolchains that nothing references', () => {
    const r = makeReport({ node: {} });
    r.toolchains.find((t) => t.id === 'java')!.issues = [
      makeIssue({ id: 'java.x', title: 'Java thing', toolchain: 'java' }),
    ];
    home(ready(r));
    expect(screen.queryByText('Java thing')).not.toBeInTheDocument();
    expect(within(panel()).getByText('Nothing needs attention right now.')).toBeInTheDocument();
  });

  it('shows warn and error issues of absent toolchains, e.g. the Store Python alias with no Python', () => {
    const r = makeReport({ node: {} });
    r.toolchains.find((t) => t.id === 'python')!.issues = [
      makeIssue({
        id: 'python.store-alias',
        toolchain: 'python',
        severity: 'warn',
        title: 'Store Python alias on PATH',
      }),
    ];
    home(ready(r));
    expect(titles()).toEqual(['Warning: Store Python alias on PATH']);
  });

  it('shows an info issue of an absent toolchain when it references a project pin', () => {
    const r = makeReport({ node: {} });
    const bun = r.toolchains.find((t) => t.id === 'bun')!;
    bun.pins = [makePin({ projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null })];
    bun.issues = [
      makeIssue({ id: 'bun.pin', toolchain: 'bun', title: 'Bun missing', detail: '~\\code\\web pins Bun 1.3' }),
    ];
    home(ready(r));
    expect(titles()).toEqual(['Info: Bun missing']);
  });

  it('dismissing removes the issue, with an accessible button per issue', async () => {
    const user = userEvent.setup();
    home();
    await user.click(within(panel()).getByRole('button', { name: 'Dismiss: Node 20 reached end of life' }));
    expect(titles()).not.toContain('Error: Node 20 reached end of life');
    expect(titles()).toHaveLength(3);
  });

  it('remembers dismissals in localStorage and across a remount', async () => {
    const user = userEvent.setup();
    const { unmount } = home();
    await user.click(within(panel()).getByRole('button', { name: /Dismiss: Python is installed/ }));
    expect(JSON.parse(localStorage.getItem(DISMISSED_KEY)!)).toEqual(['python.multiple-sources']);
    unmount();
    home();
    expect(titles().join()).not.toContain('Python is installed');
    expect(titles()).toHaveLength(3);
  });

  it('starts with previously dismissed issues hidden', () => {
    localStorage.setItem(DISMISSED_KEY, JSON.stringify(['node.eol-pinned', 'dotnet.eol-installed']));
    home();
    expect(titles()).toEqual([
      'Warning: Python is installed from two sources',
      'Info: Node 26.13.1 is installed outside rigg',
    ]);
  });

  it('still dismisses for the session when localStorage throws on write', async () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota');
    });
    const user = userEvent.setup();
    home();
    await user.click(within(panel()).getByRole('button', { name: /Dismiss: Node 20/ }));
    expect(titles()).toHaveLength(3);
  });

  it('still renders when localStorage throws on read', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    home();
    expect(titles()).toHaveLength(4);
  });

  it('offers to show dismissed issues again, and forgets the dismissals', async () => {
    const user = userEvent.setup();
    home();
    await user.click(within(panel()).getByRole('button', { name: /Dismiss: Node 20/ }));
    await user.click(within(panel()).getByRole('button', { name: /Dismiss: Node 26/ }));
    await user.click(within(panel()).getByRole('button', { name: 'Show 2 dismissed' }));
    expect(titles()).toHaveLength(4);
    expect(JSON.parse(localStorage.getItem(DISMISSED_KEY)!)).toEqual([]);
    expect(within(panel()).queryByRole('button', { name: /dismissed/ })).not.toBeInTheDocument();
  });

  it('says nothing needs attention once everything is dismissed', async () => {
    const user = userEvent.setup();
    home();
    for (const b of within(panel()).getAllByRole('button', { name: /^Dismiss/ })) await user.click(b);
    expect(within(panel()).getByText('Nothing needs attention right now.')).toBeInTheDocument();
  });

  it('Open Doctor appears only when a handler is given, and calls it', async () => {
    const onOpenDoctor = vi.fn();
    const { unmount } = home(ready(fixtureToolchains), { onOpenDoctor });
    await userEvent.setup().click(within(panel()).getByRole('button', { name: 'Open Doctor' }));
    expect(onOpenDoctor).toHaveBeenCalledTimes(1);
    unmount();
    home();
    expect(screen.queryByRole('button', { name: 'Open Doctor' })).not.toBeInTheDocument();
  });
});

describe('the alert above the tabs', () => {
  const SHADOWED = 'Another Node.js wins';
  const show = (setup: FakeSetup, move: FakeMove) => {
    resetFakeSetup(setup);
    resetFakeMove(move);
    const report = makeReport({ node: {} });
    const issue = makeIssue({ id: 'node.shadows-rigg', toolchain: 'node', severity: 'warn', title: SHADOWED });
    report.toolchains.find((t) => t.id === 'node')!.issues = [issue];
    renderWithToolchains(
      <SetupProvider>
        <MoveProvider>
          <Home onOpenToolchain={() => {}} now={TODAY} />
        </MoveProvider>
      </SetupProvider>,
      ready(report),
    );
  };

  it('is not repeated under Needs attention, also after it was dismissed', async () => {
    const move = new FakeMove('installer', 0);
    move.riggHas('24.22.3');
    show(new FakeSetup({ scale: 0, ready: true }), move);
    await screen.findByRole('button', { name: 'Fix it' });
    expect(screen.queryByText(SHADOWED)).not.toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByText(SHADOWED)).not.toBeInTheDocument();
  });

  it('that cannot offer a fix leaves the row under Needs attention', () => {
    show(new FakeSetup({ scale: 0, ready: true }), new FakeMove('none', 0));
    expect(screen.getByText(SHADOWED)).toBeInTheDocument();
  });
});

describe('Needed by your projects', () => {
  const panel = () => screen.getByRole('region', { name: 'Needs attention' });
  const note = () => within(panel()).getByRole('group', { name: 'Needed by your projects' });
  const noNote = () => screen.queryByRole('group', { name: 'Needed by your projects' });
  const bunReport = () => {
    const r = makeReport({ node: {} });
    r.toolchains.find((t) => t.id === 'bun')!.pins = [
      makePin({ projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null }),
    ];
    return r;
  };

  it('the fixture shows the bun note at the top of Needs attention', () => {
    home();
    expect(note()).toHaveTextContent('Needed by your projects');
    expect(note()).toHaveTextContent('~\\code\\web uses Bun 1.3 (package.json), not installed');
    expect(panel().querySelector('h2')!.parentElement!.nextElementSibling).toBe(note());
  });

  it('How to install leads to that row in Browse, already open', async () => {
    home();
    await userEvent.setup().click(within(note()).getByRole('button', { name: 'How to install Bun' }));
    expect(tab('Browse')).toHaveAttribute('aria-selected', 'true');
    expect(row('Bun')).toHaveTextContent('winget install --id Oven-sh.Bun -e');
  });

  it('never renders a Bun card', () => {
    home();
    expect(within(screen.getByRole('list', { name: 'Toolchains' })).queryByText('Bun')).not.toBeInTheDocument();
  });

  it('says nothing when absent toolchains have no pins', () => {
    home(ready(makeReport({ node: {} })));
    expect(noNote()).not.toBeInTheDocument();
  });

  it('dismissing removes the note and remembers it by toolchain and project', async () => {
    const user = userEvent.setup();
    const { unmount } = home(ready(bunReport()));
    await user.click(within(note()).getByRole('button', { name: /^Dismiss/ }));
    expect(noNote()).not.toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem(DISMISSED_NEEDED_KEY)!)).toEqual(['bun:~\\code\\web']);
    unmount();
    home(ready(bunReport()));
    expect(noNote()).not.toBeInTheDocument();
  });

  it('a dismissed note comes back with "Show dismissed"', async () => {
    const user = userEvent.setup();
    home(ready(bunReport()));
    await user.click(within(note()).getByRole('button', { name: /^Dismiss/ }));
    await user.click(within(panel()).getByRole('button', { name: 'Show 1 dismissed' }));
    expect(note()).toBeInTheDocument();
  });

  it('a dismissal for another project does not hide it', () => {
    localStorage.setItem(DISMISSED_NEEDED_KEY, JSON.stringify(['bun:~\\code\\other']));
    home(ready(bunReport()));
    expect(note()).toBeInTheDocument();
  });

  it('still shows and dismisses when localStorage throws', async () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    home(ready(bunReport()));
    await userEvent.setup().click(within(note()).getByRole('button', { name: /^Dismiss/ }));
    expect(noNote()).not.toBeInTheDocument();
  });

  it('with only a note, "Nothing needs attention" is not shown', () => {
    home(ready(bunReport()));
    expect(within(panel()).queryByText('Nothing needs attention right now.')).not.toBeInTheDocument();
  });
});

describe('Projects panel', () => {
  const panel = () => screen.getByRole('region', { name: 'Projects' });

  it('groups pins by project from the fixture', () => {
    home();
    const rows = within(panel())
      .getAllByRole('listitem')
      .filter((li) => li.querySelector('p'));
    expect(rows.map((r) => r.querySelector('p')!.textContent)).toEqual([
      '~\\code\\api',
      '~\\code\\ml',
      '~\\code\\web',
      '~\\legacy\\shop',
    ]);
    expect(within(panel()).getByText('4 projects')).toBeInTheDocument();
    expect(within(rows[0]).getByText(/24 · \.nvmrc/)).toBeInTheDocument();
    expect(within(rows[0]).getByText(/10\.0\.100 · global\.json/)).toBeInTheDocument();
  });

  it('flags a pin on an end-of-life version, and says so for screen readers', () => {
    home();
    const chip = within(panel()).getByTitle('Node.js 20.19.5 from .nvmrc: end of life');
    expect(chip).toHaveClass('text-update');
    expect(chip).toHaveTextContent('Node.js: 20.19.5 · .nvmrc (end of life)');
  });

  it('flags a pin that resolves to nothing installed', () => {
    const r = makeReport({ node: { pins: [makePin({ spec: '18', resolved: null })] } });
    home(ready(r));
    expect(within(panel()).getByTitle('Node.js 18 from .nvmrc: not installed')).toHaveTextContent('(not installed)');
  });

  it('a healthy pin is not flagged', () => {
    home();
    expect(within(panel()).getByTitle('Node.js 24 from .nvmrc')).not.toHaveClass('text-update');
  });

  it('shows a pin to an absent toolchain as an amber "not installed" chip', () => {
    home();
    const chip = within(panel()).getByTitle('Bun 1.3 from package.json: not installed');
    expect(chip).toHaveClass('text-update');
    expect(chip).toHaveTextContent('not installed');
  });

  it('has an empty note and singular count', () => {
    home(ready(makeReport({ node: {} })));
    expect(within(panel()).getByText(/No project pins yet/)).toBeInTheDocument();
    expect(within(panel()).getByText('0 projects')).toBeInTheDocument();
  });

  it('uses the singular for one project', () => {
    home(ready(makeReport({ node: { pins: [makePin()] } })));
    expect(within(panel()).getByText('1 project')).toBeInTheDocument();
  });
});

describe('states', () => {
  it('shows a loading skeleton, not cards', () => {
    home(ctx({ status: 'loading' }));
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Toolchains' })).not.toBeInTheDocument();
  });

  it('shows the error with a working Retry', async () => {
    const rescan = vi.fn();
    home(ctx({ status: 'error', message: 'detector crashed' }, { rescan }));
    expect(screen.getByRole('alert')).toHaveTextContent('detector crashed');
    await userEvent.setup().click(screen.getByRole('button', { name: 'Retry' }));
    expect(rescan).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('list', { name: 'Toolchains' })).not.toBeInTheDocument();
  });

  it('with nothing installed it says so, and Browse tools opens Browse', async () => {
    home(ready(makeReport()));
    expect(screen.getByRole('heading', { name: "It's quiet in here" })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Needs attention' })).not.toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole('button', { name: 'Browse tools' }));
    expect(tab('Browse')).toHaveAttribute('aria-selected', 'true');
    expect(tab('Browse')).toHaveFocus();
  });
});

describe('without the scan context at all', () => {
  it('renders the loading state', () => {
    render(<Home onOpenToolchain={() => {}} />);
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
  });
});
