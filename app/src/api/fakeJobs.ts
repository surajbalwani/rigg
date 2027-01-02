import { fixtureToolchains } from './fixtures/toolchains';
import type { AdoptPlan } from './adopt';
import { getFakeMove } from './fixtures/move';
import type {
  ChangedEvent,
  JobError,
  JobEvent,
  JobRequest,
  JobResult,
  JobState,
  JobSubscriber,
  JobSummary,
  MoveStep,
  ResolveResult,
  Stage,
} from './jobs';
import type { InstalledVersion, Toolchain, ToolchainId, ToolchainsReport } from './toolchains';
import { fixtureReport } from './fixtures/globalTools';
import type { GlobalPackage, GlobalToolsReport, NodeGlobals } from './globalTools';
import { validatePackageName, validateSpec } from '../pages/globalTools/npmValidate';
import { parentDir } from '../pages/setup/model';
import { lineForVersion, phaseAt } from '../pages/toolchains/timeline';

/**
 * The browser stand-in for the Rust job queue (`npm run dev`, tests). It replays the same event
 * sequence as the real thing: index -> signature -> download (progress) -> verify -> extract ->
 * finalize (adopt: verify -> copy (progress) -> finalize), and it changes a copy of the fixture so the Toolchains page reflects what you did.
 * Failures can be injected with `?fail=<stage>` in the URL or `runner.failAt(stage)`.
 */

interface Release {
  version: string;
  lts: string | null;
}

const INDEX: Release[] = [
  { version: '26.13.1', lts: null },
  { version: '24.22.3', lts: 'Krypton' },
  { version: '22.23.5', lts: 'Jod' },
  { version: '20.19.5', lts: 'Iron' },
  { version: '18.20.8', lts: 'Hydrogen' },
];

const cmp = (a: string, b: string): number => {
  const [x, y] = [a.split('.').map(Number), b.split('.').map(Number)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i];
  return 0;
};
const newest = (rs: Release[]): Release | null =>
  rs.reduce<Release | null>((b, r) => (!b || cmp(r.version, b.version) > 0 ? r : b), null);

/** Same accepted forms as `rigg install`: exact, major, major.minor, lts, lts/<name>, latest, >=N. */
export function fakeResolve(spec: string): ResolveResult {
  const raw = spec.trim();
  const s = raw.toLowerCase();
  const none = (): ResolveResult => ({ version: null, reason: `No Node.js release matches '${raw}'.` });
  if (s === '') return { version: null, reason: 'Enter a version, such as 24 or lts/*.' };
  const pick = (r: Release | null): ResolveResult => (r ? { version: r.version } : none());
  if (s === 'latest' || s === 'current' || s === 'node') return pick(newest(INDEX));
  if (s === 'lts' || s === 'lts/*') return pick(newest(INDEX.filter((r) => r.lts)));
  if (s.startsWith('lts/')) return pick(newest(INDEX.filter((r) => r.lts?.toLowerCase() === s.slice(4))));
  const num = s.replace(/^v/, '');
  if (/^\d+(\.\d+){0,2}$/.test(num)) {
    const exact = num.split('.').length === 3;
    return pick(newest(INDEX.filter((r) => (exact ? r.version === num : r.version.startsWith(`${num}.`)))));
  }
  const range = /^>=\s*(\d+)$/.exec(s);
  if (range) return pick(newest(INDEX.filter((r) => Number(r.version.split('.')[0]) >= Number(range[1]))));
  return { version: null, reason: `'${raw}' is not a version rigg understands. Try 24, 22.11, lts/* or >=20.` };
}

export interface FakeFailure {
  stage: Stage;
  error?: JobError;
}

const DEFAULT_ERRORS: Record<Stage, JobError> = {
  index: {
    code: 'network',
    message: 'Could not reach nodejs.org to read the release list.',
    hint: 'Check your connection and try again.',
  },
  signature: {
    code: 'signature',
    message: "The release signature didn't verify, so nothing was installed.",
    hint: 'Retry; if it keeps failing, the download source may be tampered with.',
  },
  download: {
    code: 'network',
    message: 'The download stopped before it finished (connection reset).',
    hint: 'Check your connection and retry.',
  },
  verify: {
    code: 'checksum',
    message: "The downloaded file's checksum doesn't match the signed list.",
    hint: 'Retry the install to download it again.',
  },
  extract: {
    code: 'extract',
    message: 'The archive could not be unpacked (not enough disk space).',
    hint: 'Free some disk space and retry.',
  },
  copy: {
    code: 'io',
    message: 'The copy stopped before it finished (not enough disk space).',
    hint: 'Free some disk space and retry. The original was not touched.',
  },
  npm: { code: 'io', message: 'npm stopped before it finished (EPERM: operation not permitted).', hint: null },
  finalize: {
    code: 'io',
    message: 'Could not move the new version into place (access denied).',
    hint: 'Close programs using the rigg folder and retry.',
  },
};

const STAGES: Stage[] = ['index', 'signature', 'download', 'verify', 'extract', 'copy', 'npm', 'finalize'];

/** What `npm i -g <pkg>` installs in the browser fake, and the commands it adds. */
const LATEST: Record<string, string> = {
  typescript: '6.0.2',
  '@angular/cli': '22.2.1',
  nodemon: '3.1.10',
  pm2: '6.0.8',
  serve: '14.2.4',
};
const KNOWN_BINS: Record<string, string[]> = {
  typescript: ['tsc', 'tsserver'],
  '@angular/cli': ['ng'],
  pm2: ['pm2', 'pm2-runtime'],
};
const binsOf = (pkg: string): string[] => KNOWN_BINS[pkg] ?? [pkg.replace(/^@[^/]+\//, '')];
const byPackageName = (a: GlobalPackage, b: GlobalPackage) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
const GLOBAL_KEY = '\u0000';
type GlobalRequest = Extract<JobRequest, { kind: 'global-install' | 'global-update' | 'global-uninstall' }>;
const ADOPT_BYTES = 98_400_000;
const ADOPT_FILES = 1234;
const sameDir = (a: string, b: string): boolean => parentDir(a).toLowerCase() === parentDir(b).toLowerCase();
const DOWNLOAD_BYTES = 36_400_000;

const nodeOf = (r: ToolchainsReport): Toolchain => r.toolchains.find((t) => t.id === 'node')!;
const FIXTURE_TODAY = Date.UTC(2026, 10, 21);

/** Installs compare their spec trimmed; every other kind needs a byte-identical request. */
function sameRequest(a: JobRequest, b: JobRequest): boolean {
  if (a.kind === 'install' && b.kind === 'install')
    return a.toolchain === b.toolchain && a.spec.trim() === b.spec.trim();
  if (a.kind === 'adopt' && b.kind === 'adopt') return a.toolchain === b.toolchain && sameDir(a.path, b.path);
  return JSON.stringify(a) === JSON.stringify(b);
}

class Cancelled extends Error {}
class Failed extends Error {
  readonly error: JobError;
  constructor(error: JobError) {
    super(error.message);
    this.error = error;
  }
}

interface Job {
  summary: JobSummary;
  cancelled: boolean;
  wake: (() => void) | null;
}

export interface FakeOptions {
  /** Multiplies every delay; 0 makes the runner as fast as the event loop allows. */
  scale?: number;
  failAt?: FakeFailure | null;
}

export class FakeJobRunner {
  private jobs = new Map<string, Job>();
  private subs = new Set<JobSubscriber>();
  private chain: Promise<void> = Promise.resolve();
  private seq = 0;
  private removed = new Set<string>();
  private added: InstalledVersion[] = [];
  private defaultVersion: string | null | undefined; // undefined = as in the fixture
  /** npm global changes by `<nodeVersion>\0<package>`: the package now installed, or null when removed. */
  private globalDeltas = new Map<string, GlobalPackage | null>();
  scale: number;
  failure: FakeFailure | null;
  /** Versions set on project folders by `pin-project`, by folder. */
  readonly pins = new Map<string, string>();

  constructor(opts: FakeOptions = {}) {
    this.scale = opts.scale ?? 1;
    this.failure = opts.failAt ?? null;
  }

  failAt(stage: Stage | null, error?: JobError): void {
    this.failure = stage ? { stage, error } : null;
  }

  subscribe(h: JobSubscriber): () => void {
    this.subs.add(h);
    return () => {
      this.subs.delete(h);
    };
  }

  private emit(e: JobEvent): void {
    for (const s of [...this.subs]) s.onJob(e);
  }
  private emitChanged(e: ChangedEvent): void {
    for (const s of [...this.subs]) s.onChanged(e);
  }

  list(): JobSummary[] {
    return [...this.jobs.values()].map((j) => ({ ...j.summary }));
  }

  resolve(toolchain: ToolchainId, spec: string): ResolveResult {
    if (toolchain !== 'node') return { version: null, reason: 'Only Node.js can be installed so far.' };
    return fakeResolve(spec);
  }

  cancel(jobId: string): { cancelled: boolean } {
    const j = this.jobs.get(jobId);
    const s = j?.summary.state;
    if (!j || s === 'succeeded' || s === 'failed' || s === 'cancelled') return { cancelled: false };
    j.cancelled = true;
    j.wake?.();
    return { cancelled: true };
  }

  start(request: JobRequest): { jobId: string } {
    const clash = [...this.jobs.values()].some(
      (j) => (j.summary.state === 'queued' || j.summary.state === 'running') && sameRequest(j.summary.request, request),
    );
    if (clash) {
      // The real queue rejects at start_job, so no job exists.
      throw {
        code: 'busy',
        message: 'The same request is already queued or running.',
        hint: 'Wait for it to finish, then try again.',
      } satisfies JobError;
    }
    const jobId = `job-${++this.seq}`;
    const job: Job = {
      summary: { jobId, request, state: 'queued', startedAt: null, finishedAt: null, result: null, error: null },
      cancelled: false,
      wake: null,
    };
    this.jobs.set(jobId, job);
    this.emit({ jobId, type: 'state', state: 'queued' });
    this.chain = this.chain.then(() => this.run(job));
    return { jobId };
  }

  private setState(job: Job, state: JobState): void {
    job.summary.state = state;
    const { result, error } = job.summary;
    const finished = state === 'succeeded' || state === 'failed' || state === 'cancelled';
    this.emit({
      jobId: job.summary.jobId,
      type: 'state',
      state,
      ...(finished && result ? { result } : {}),
      ...(finished && error ? { error } : {}),
    });
  }

  private wait(job: Job, ms: number): Promise<void> {
    return new Promise((resolve, reject) => {
      if (job.cancelled) return reject(new Cancelled());
      const t = setTimeout(() => {
        job.wake = null;
        resolve();
      }, ms * this.scale);
      job.wake = () => {
        clearTimeout(t);
        job.wake = null;
        reject(new Cancelled());
      };
    });
  }

  private failHere(stage: Stage): void {
    if (this.failure?.stage === stage) throw new Failed(this.failure.error ?? DEFAULT_ERRORS[stage]);
  }

  private async stage(job: Job, stage: Stage, ms: number): Promise<void> {
    this.emit({ jobId: job.summary.jobId, type: 'stage', stage });
    await this.wait(job, ms);
    this.failHere(stage);
  }

  private async steps(
    job: Job,
    stage: 'download' | 'extract' | 'copy',
    n: number,
    total: number,
    ms: number,
  ): Promise<void> {
    this.emit({ jobId: job.summary.jobId, type: 'stage', stage });
    for (let i = 1; i <= n; i++) {
      await this.wait(job, ms);
      if (i === Math.ceil(n / 2)) this.failHere(stage); // fail part-way through
      this.emit({ jobId: job.summary.jobId, type: 'progress', stage, done: Math.round((total * i) / n), total });
    }
  }

  private async run(job: Job): Promise<void> {
    const s = job.summary;
    try {
      if (job.cancelled) throw new Cancelled();
      this.setState(job, 'running');
      s.startedAt = new Date().toISOString();
      s.result = await this.execute(job);
      s.finishedAt = new Date().toISOString();
      this.setState(job, 'succeeded');
    } catch (e) {
      s.finishedAt = new Date().toISOString();
      if (e instanceof Failed) {
        s.error = e.error;
        this.setState(job, 'failed');
      } else {
        s.error = { code: 'cancelled', message: 'Cancelled. Nothing was changed.', hint: null };
        this.setState(job, 'cancelled');
      }
    }
    this.emitChanged({ toolchains: [s.request.toolchain] });
  }

  private async execute(job: Job): Promise<JobResult> {
    const req = job.summary.request;
    if (req.kind === 'install') return this.install(job, req.spec);
    if (req.kind === 'uninstall') {
      await this.wait(job, 400);
      return this.uninstall(req.version, req.force === true);
    }
    if (req.kind === 'set-default') {
      await this.wait(job, 300);
      return this.setDefault(req.version);
    }
    if (req.kind === 'adopt') return this.adopt(job, req.toolchain, req.path);
    if (req.kind === 'pin-project') return this.pin(job, req.dir, req.spec);
    if (req.kind === 'move') return this.move(job, req);
    if (req.kind === 'global-install' || req.kind === 'global-update' || req.kind === 'global-uninstall')
      return this.globalJob(job, req);
    // Every kind is handled above; this answers a request the types don't know about.
    const { kind } = req as JobRequest;
    throw new Failed({ code: 'unsupported', message: `"${kind}" isn't supported yet.`, hint: null });
  }

  /** Like `rigg use` in a project folder: installs the version when it is missing, then writes the file. */
  private async pin(job: Job, dir: string, spec: string): Promise<JobResult> {
    await this.wait(job, 250);
    const { version } = fakeResolve(spec);
    if (version === null) {
      throw new Failed({ code: 'invalid-spec', message: fakeResolve(spec).reason ?? 'No match.', hint: null });
    }
    const missing = !this.installed().some((v) => v.version === version && v.source === 'rigg');
    if (missing) await this.install(job, spec);
    this.pins.set(dir, spec.trim());
    return { kind: 'pin-project', file: `${dir}\\.nvmrc`, spec: spec.trim(), installed: missing };
  }

  private async install(job: Job, spec: string): Promise<JobResult> {
    await this.stage(job, 'index', 250);
    const r = fakeResolve(spec);
    if (r.version === null) {
      const invalid = r.reason?.includes('not a version') || spec.trim() === '';
      throw new Failed({
        code: invalid ? 'invalid-spec' : 'no-match',
        message: r.reason ?? 'No match.',
        hint: 'Try lts/* or a major such as 24.',
      });
    }
    const version = r.version;
    {
      const have = this.installed().some((v) => v.version === version && v.source === 'rigg');
      await this.stage(job, 'signature', 400);
      if (have) {
        return { kind: 'install', version, path: this.pathOf(version), alreadyInstalled: true, setAsDefault: false };
      }
      await this.steps(job, 'download', 12, DOWNLOAD_BYTES, 150);
      await this.stage(job, 'verify', 300);
      await this.steps(job, 'extract', 6, 2840, 150);
      await this.stage(job, 'finalize', 250);
      const first = !this.installed().some((v) => v.isDefault);
      this.added.push(this.versionRecord(version, first));
      this.removed.delete(version);
      if (first) this.defaultVersion = version;
      return { kind: 'install', version, path: this.pathOf(version), alreadyInstalled: false, setAsDefault: first };
    }
  }

  /** What `adopt_preview` answers: a scanned outside install by its folder (or node.exe), else a refusal. */
  adoptPlan(toolchain: string, path: string): AdoptPlan {
    if (toolchain !== 'node') {
      throw { code: 'unsupported', message: 'Only Node.js can be adopted so far.', hint: null } satisfies JobError;
    }
    const dir = parentDir(path);
    const found = this.installed().find((v) => v.source !== 'rigg' && sameDir(v.path, dir));
    if (!found) {
      throw {
        code: 'invalid-path',
        message: `no node.exe in ${dir}`,
        hint: 'Pick the folder that holds node.exe.',
      } satisfies JobError;
    }
    return {
      version: found.version,
      from: dir,
      to: this.pathOf(found.version),
      bytes: ADOPT_BYTES,
      files: ADOPT_FILES,
      alreadyInstalled: this.installed().some((v) => v.version === found.version && v.source === 'rigg'),
      willSetDefault: !this.installed().some((v) => v.isDefault),
      warnings: [`skipped 1 link inside the folder: ${dir}\\corepack`],
    };
  }

  private async adopt(job: Job, toolchain: string, path: string): Promise<JobResult> {
    this.emit({ jobId: job.summary.jobId, type: 'stage', stage: 'verify' });
    await this.wait(job, 300);
    this.failHere('verify');
    let plan: AdoptPlan;
    try {
      plan = this.adoptPlan(toolchain, path);
    } catch (e) {
      throw new Failed(e as JobError);
    }
    const base = { kind: 'adopt', version: plan.version, from: plan.from, to: plan.to } as const;
    if (plan.alreadyInstalled) return { ...base, alreadyInstalled: true, setAsDefault: false };
    await this.steps(job, 'copy', 10, plan.bytes, 100);
    await this.stage(job, 'finalize', 250);
    this.added.push(this.versionRecord(plan.version, plan.willSetDefault));
    this.removed.delete(plan.version);
    if (plan.willSetDefault) this.defaultVersion = plan.version;
    return { ...base, alreadyInstalled: false, setAsDefault: plan.willSetDefault };
  }

  /** docs/api/move.md: get everything first, then remove. */
  private async move(job: Job, req: Extract<JobRequest, { kind: 'move' }>): Promise<JobResult> {
    const fake = getFakeMove();
    const scan = await fake.scan();
    if (scan.id !== req.scan) {
      throw new Failed({ code: 'stale-preview', message: 'What is installed changed since it was shown.', hint: null });
    }
    const everything = req.mode === 'everything';
    const found = [...new Set(scan.groups.flatMap((g) => g.versions.map((v) => v.version)))];
    const versions = everything ? found : [INDEX[0].version];
    const names = everything
      ? [...new Set([...scan.groups.flatMap((g) => g.tools), ...scan.sharedTools].map((t) => t.name))]
      : [];
    const get = everything ? ('copy' as const) : ('install' as const);
    const plan: { step: MoveStep; name: string }[] = [
      ...versions.map((v) => ({ step: get, name: `Node ${v}` })),
      ...(names.length > 0 ? [{ step: 'tools' as const, name: scan.groups[0]?.name ?? 'npm' }] : []),
      ...(scan.needsPath ? [{ step: 'path' as const, name: 'PATH' }] : []),
      ...scan.groups.map((g) => ({ step: 'remove' as const, name: g.name })),
    ];
    const { jobId } = job.summary;
    for (const [i, { step, name }] of plan.entries()) {
      const removing = step === 'remove';
      this.emit({ jobId, type: 'step', step, name, index: i + 1, total: plan.length, canStop: !removing });
      if (step === 'copy' || step === 'install') {
        if (fake.copyFails) throw new Failed(DEFAULT_ERRORS.copy);
        await this.steps(job, step === 'copy' ? 'copy' : 'download', 5, ADOPT_BYTES, 120);
      } else if (!removing) await this.wait(job, 500);
      // The first removal can't be undone, so from here Stop is ignored.
      else await new Promise((r) => setTimeout(r, 800 * this.scale));
    }
    for (const version of versions) {
      if (this.installed().some((v) => v.version === version && v.source === 'rigg')) continue;
      const first = !this.installed().some((v) => v.isDefault);
      this.added.push(this.versionRecord(version, first));
      this.removed.delete(version);
      if (first) this.defaultVersion = version;
    }
    const left = fake.finish(versions, names);
    return { kind: 'move', mode: req.mode, versions, tools: names, left };
  }

  /** The npm globals as they are now: the fixture's, or `base`, plus what this runner changed. */
  globals(base: NodeGlobals[] = fixtureReport.nodeGlobals): NodeGlobals[] {
    return base.map((g) => {
      let packages = g.packages;
      for (const [key, change] of this.globalDeltas) {
        const [version, name] = key.split(GLOBAL_KEY);
        if (version !== g.nodeVersion) continue;
        packages = packages.filter((p) => p.name !== name);
        if (change) packages = [...packages, change];
      }
      return { ...g, packages: [...packages].sort(byPackageName) };
    });
  }

  /** Applies this runner's npm global changes to a Global tools scan, leaving it as is when there are none. */
  applyGlobals(report: GlobalToolsReport): GlobalToolsReport {
    return this.globalDeltas.size === 0 ? report : { ...report, nodeGlobals: this.globals(report.nodeGlobals) };
  }

  private async globalJob(job: Job, req: GlobalRequest): Promise<JobResult> {
    const { nodeVersion, package: pkg } = req;
    const spec = req.kind === 'global-install' ? (req.spec ?? '') : '';
    const bad = validatePackageName(pkg) ?? validateSpec(spec);
    if (bad) throw new Failed({ code: 'invalid-spec', message: bad, hint: null });
    const here = this.globals().find((g) => g.nodeVersion === nodeVersion);
    if (!here)
      throw new Failed({ code: 'not-installed', message: `Node ${nodeVersion} is not installed by rigg`, hint: null });
    const current = here.packages.find((p) => p.name === pkg);
    if (req.kind !== 'global-install' && !current) {
      throw new Failed({
        code: 'not-installed',
        message: `${pkg} is not installed for Node ${nodeVersion}`,
        hint: null,
      });
    }

    const log = (message: string) => this.emit({ jobId: job.summary.jobId, type: 'log', level: 'info', message });
    const verb = req.kind === 'global-uninstall' ? 'uninstall' : 'install';
    const target =
      req.kind === 'global-install' && spec.trim() !== ''
        ? `${pkg}@${spec.trim()}`
        : req.kind === 'global-uninstall'
          ? pkg
          : `${pkg}@latest`;
    this.emit({ jobId: job.summary.jobId, type: 'stage', stage: 'npm' });
    log(`npm ${verb} -g ${target}`);
    await this.wait(job, 250);
    this.failHere('npm');
    if (verb === 'install' && !(pkg in LATEST) && /^does-not-exist/.test(pkg)) {
      log('npm error code E404');
      log(`npm error 404 Not Found - GET https://registry.npmjs.org/${pkg} - Not found`);
      throw new Failed({
        code: 'no-match',
        message: `404 Not Found - GET https://registry.npmjs.org/${pkg} - Not found`,
        hint: null,
      });
    }
    log(verb === 'install' ? `npm http fetch GET 200 https://registry.npmjs.org/${pkg}` : `npm info removing ${pkg}`);
    await this.wait(job, 350);
    log(verb === 'install' ? 'added 1 package in 2s' : 'removed 1 package in 1s');
    await this.wait(job, 200);
    await this.stage(job, 'finalize', 150);

    const key = `${nodeVersion}${GLOBAL_KEY}${pkg}`;
    if (req.kind === 'global-uninstall') {
      this.globalDeltas.set(key, null);
      return { kind: 'global-uninstall', nodeVersion, package: pkg, removedBins: current!.bins };
    }
    const exact = /^v?(\d+\.\d+\.\d+)$/.exec(spec.trim())?.[1];
    const version = exact ?? LATEST[pkg] ?? '1.0.0';
    const bins = current?.bins ?? binsOf(pkg);
    this.globalDeltas.set(key, { name: pkg, version, bins });
    return { kind: req.kind, nodeVersion, package: pkg, version, bins };
  }

  private pathOf(version: string): string {
    return `~\\AppData\\Local\\rigg\\versions\\node\\${version}`;
  }

  private versionRecord(version: string, isDefault: boolean): InstalledVersion {
    const line = lineForVersion(nodeOf(fixtureToolchains).lines, version);
    const phase = line ? phaseAt(line, FIXTURE_TODAY) : 'unknown';
    return {
      version,
      kind: 'runtime',
      path: this.pathOf(version),
      source: 'rigg',
      isDefault,
      phase,
      eolDate: null,
      sizeBytes: null,
    };
  }

  /** The Node versions as they are now: the fixture plus what this runner changed. */
  installed(): InstalledVersion[] {
    const base = nodeOf(fixtureToolchains).installed.filter((v) => !this.removed.has(v.version) || v.source !== 'rigg');
    const all = [
      ...base,
      ...this.added.filter((a) => !base.some((b) => b.version === a.version && b.source === 'rigg')),
    ];
    if (this.defaultVersion === undefined) return all;
    return all.map((v) => ({ ...v, isDefault: v.source === 'rigg' && v.version === this.defaultVersion }));
  }

  private async uninstall(version: string, force: boolean): Promise<JobResult> {
    const v = this.installed().find((i) => i.version === version && i.source === 'rigg');
    if (!v)
      throw new Failed({ code: 'not-installed', message: `Node.js ${version} isn't installed by rigg.`, hint: null });
    if (v.isDefault && !force) {
      throw new Failed({
        code: 'is-default',
        message: `node v${version} is the global default`, // the core's wording
        hint: 'Set another default first, or uninstall with force',
      });
    }
    this.removed.add(version);
    this.added = this.added.filter((a) => a.version !== version);
    if (v.isDefault) this.defaultVersion = null;
    return { kind: 'uninstall', version, clearedDefault: v.isDefault };
  }

  private async setDefault(version: string): Promise<JobResult> {
    if (!this.installed().some((v) => v.version === version && v.source === 'rigg')) {
      throw new Failed({ code: 'not-installed', message: `Node.js ${version} isn't installed by rigg.`, hint: null });
    }
    this.defaultVersion = version;
    return { kind: 'set-default', version };
  }

  /** Applies this runner's changes to a scan report, so the Toolchains page shows them. */
  apply(report: ToolchainsReport): ToolchainsReport {
    if (this.removed.size === 0 && this.added.length === 0 && this.defaultVersion === undefined) return report;
    const installed = this.installed();
    const active = installed.find((v) => v.isDefault) ?? null;
    return {
      ...report,
      toolchains: report.toolchains.map((t) =>
        t.id === 'node'
          ? {
              ...t,
              installed,
              active,
              configuredDefault: this.defaultVersion === undefined ? t.configuredDefault : this.defaultVersion,
            }
          : t,
      ),
    };
  }
}

let runner: FakeJobRunner | null = null;

/** The shared browser runner. `?fail=download` in the URL makes installs fail at that stage. */
export function getFakeRunner(): FakeJobRunner {
  if (!runner) {
    runner = new FakeJobRunner();
    const fail = new URLSearchParams(globalThis.location?.search ?? '').get('fail');
    if (fail && (STAGES as string[]).includes(fail)) runner.failAt(fail as Stage);
    (globalThis as { riggFake?: FakeJobRunner }).riggFake = runner;
  }
  return runner;
}

export function resetFakeRunner(next: FakeJobRunner | null = null): void {
  runner = next;
}

export const applyFakeGlobals = (report: GlobalToolsReport): GlobalToolsReport =>
  runner ? runner.applyGlobals(report) : report;
export const applyFakeChanges = (report: ToolchainsReport): ToolchainsReport =>
  runner ? runner.apply(report) : report;
