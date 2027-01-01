/**
 * The app's name lives in one place, `src/brand.ts`. These tests change it and check the screens follow,
 * and guard against the name being typed into UI copy again.
 */
import { render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import tauriConf from '../../src-tauri/tauri.conf.json';
import indexHtml from '../../index.html?raw';
import { FakeMove, resetFakeMove } from '../api/fixtures/move';
import { FakeSetup, resetFakeSetup } from '../api/fixtures/setup';
import TitleBar from '../components/TitleBar';
import MoveWindow from '../pages/move/MoveWindow';
import Settings from '../pages/Settings';
import { JobsProvider } from '../state/jobs';
import { MoveProvider } from '../state/move';
import { SetupProvider } from '../state/setup';

vi.mock('../brand', () => ({ APP_NAME: 'Acme' }));

beforeEach(() => {
  resetFakeSetup(new FakeSetup({ scale: 0 }));
  resetFakeMove(new FakeMove('nvm', 0));
  localStorage.clear();
});

const mount = (ui: React.ReactElement) =>
  render(
    <SetupProvider>
      <JobsProvider>
        <MoveProvider>{ui}</MoveProvider>
      </JobsProvider>
    </SetupProvider>,
  );

describe('configurable app name', () => {
  it('is what the window on start says', async () => {
    const { container } = mount(<MoveWindow onClose={() => {}} onDone={() => {}} />);
    await screen.findByRole('radio', { name: /^Do it myself/ });
    expect(container.textContent).toContain('What should Acme do with them?');
    expect(container.textContent).not.toMatch(/\brigg\b/);
  });

  it('is what Settings and the title bar say', async () => {
    const { container } = mount(<Settings onMove={() => {}} />);
    const titleBar = render(<TitleBar />, { container: document.body.appendChild(document.createElement('div')) });
    await screen.findByRole('button', { name: 'Move into Acme' });
    await screen.findByText('Not set up');
    // Paths such as ...\rigg\bin are folders on disk, not the name.
    expect(container.textContent?.replace(/\\rigg\\/g, '')).not.toMatch(/\brigg\b/);
    expect(titleBar.container).toHaveTextContent('Acme');
  });
});

// Files that stand in for the Rust core in the browser; their messages mimic it.
const SOURCES = import.meta.glob(
  ['/src/**/*.{ts,tsx}', '!/src/**/*.test.{ts,tsx}', '!/src/test/**', '!/src/api/fixtures/**', '!/src/api/fake*.ts'],
  { query: '?raw', import: 'default', eager: true },
) as Record<string, string>;

/** Drops comments, then the uses of "rigg" that are identifiers, storage keys or file names, not copy. */
const copyOnly = (src: string) =>
  src
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/(^|\s)\/\/.*$/gm, '$1')
    .replace(/\b(rigg|title|label):\s*'rigg'/g, '$1: NAME_AS_COPY_rigg ')
    .replace(
      /'rigg'|rigg:\/\/|\brigg\.(dismiss|setup|move)[\w.]*|rigg-shim(\.exe)?|\brigg:(?=\w)|\w\.rigg(?=\.\w)|'node\.shadows-rigg'/g,
      '',
    )
    // Object keys named after the source id (`rigg: APP_NAME`), not a sentence that ends in "rigg:".
    .replace(/(^\s*|[{,;]\s*)rigg\??:/gm, '$1');

describe('the name is not typed into copy', () => {
  it('has no literal "rigg" outside src/brand.ts', () => {
    const hits = Object.entries(SOURCES)
      .filter(([file]) => file !== '/src/brand.ts')
      .flatMap(([file, src]) =>
        copyOnly(src)
          .split('\n')
          .filter((line) => /\brigg\b|NAME_AS_COPY_rigg/.test(line))
          .map((line) => `${file}: ${line.trim().slice(0, 90)}`),
      );
    expect(hits).toEqual([]);
  });

  it('matches the window title, product name and page title', async () => {
    const { APP_NAME } = await vi.importActual<typeof import('../brand')>('../brand');
    expect(tauriConf.productName).toBe(APP_NAME);
    expect(tauriConf.app.windows[0].title).toBe(APP_NAME);
    expect(indexHtml).toContain(`<title>${APP_NAME}</title>`);
  });
});
