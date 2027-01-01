# Actions: Rust ↔ UI contract (M2.1)

Status: v1, 2026-11-21. Implement test-first (CONTRIBUTING.md). This makes the app able to change things. Node is the only toolchain with actions in M2; other toolchains return `unsupported`.

## Principles
- **One job queue in Rust.** Every state-changing action is a job. Jobs run one at a time per toolchain, so two installs or an install plus an uninstall of the same version never race. Read-only commands (`scan_*`) never wait on the queue.
- **Same code path as the CLI.** Actions call the same `rigg-core` functions the CLI uses. No logic lives only in the app.
- **Progress and results via events.** `start_job` returns at once with the job id; progress streams as events, and the final `state` event carries the job's `result` or `error` (so does `list_jobs`).
- **Cancellable.** Downloads and extraction stop cleanly. Partial files are removed, and an installed version is either fully present or absent (atomic rename, as today).
- **Never touch the real PATH/registry without the user asking for it on a button that says so** (`setup` is separate; see `setup.md` in M2.4).

## Commands

| Command | Args | Returns |
|---|---|---|
| `start_job` | `{ request: JobRequest }` | `{ jobId: string }` immediately; the job is queued. Rejected with a `JobError` (`busy`) when an identical request is already queued or running |
| `cancel_job` | `{ jobId }` | `{ cancelled: boolean }` (false if already finished) |
| `list_jobs` | none | `JobSummary[]` (queued, running, and the last 20 finished), oldest first; ids look like `job-12` |
| `resolve_spec` | `{ toolchain, spec }` | `{ version: string \| null, reason?: string }`: preview of what an install would pick (uses the cached index; no network unless the cache is empty) |

```ts
type JobRequest =
  | { kind: 'install';     toolchain: 'node'; spec: string }          // "22", "lts/*", ">=20"
  | { kind: 'uninstall';   toolchain: 'node'; version: string; force?: boolean }
  | { kind: 'set-default'; toolchain: 'node'; version: string }
  | { kind: 'pin-project'; toolchain: 'node'; dir: string; spec: string }  // same rules as `rigg use`
  | { kind: 'adopt';       toolchain: 'node'; path: string }           // M2.3
  | { kind: 'move';        toolchain: 'node'; mode: 'everything' | 'fresh'; scan: string }  // move.md
  | { kind: 'global-install' | 'global-update' | 'global-uninstall'; /* ... */ };  // M2.6, see global-tools.md v3

type JobState = 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled';

interface JobSummary {
  jobId: string;
  request: JobRequest;
  state: JobState;
  startedAt: string | null;   // ISO
  finishedAt: string | null;
  result: JobResult | null;
  error: JobError | null;
}

type JobResult =
  | { kind: 'install'; version: string; path: string; alreadyInstalled: boolean; setAsDefault: boolean }
  | { kind: 'uninstall'; version: string; clearedDefault: boolean }
  | { kind: 'set-default'; version: string }
  | { kind: 'pin-project'; file: string; spec: string; installed: boolean }
  | { kind: 'adopt'; version: string; from: string; to: string; alreadyInstalled: boolean; setAsDefault: boolean }  // see adopt.md
  | { kind: 'move'; /* ... */ }  // move.md
  | { kind: 'global-install' | 'global-update' | 'global-uninstall'; /* ... */ };  // global-tools.md v3

interface JobError {
  code: 'not-installed' | 'is-default' | 'no-match' | 'network' | 'signature' | 'checksum'
      | 'extract' | 'io' | 'cancelled' | 'unsupported' | 'busy' | 'invalid-spec' | 'invalid-path'
      | 'stale-preview';  // invalid-path: adopt.md; stale-preview: move.md
  message: string;     // human sentence, root cause first (see B12)
  hint: string | null; // a valid command or action ("Run: rigg install")
}
```

## Events

Event name `rigg://job`, payload:

```ts
type JobEvent =
  | { jobId: string; type: 'state'; state: JobState; result?: JobResult; error?: JobError }  // result/error only on finished states
  | { jobId: string; type: 'stage'; stage: 'index' | 'signature' | 'download' | 'verify' | 'extract' | 'copy' | 'npm' | 'finalize' }
  | { jobId: string; type: 'progress'; stage: 'download' | 'extract' | 'copy'; done: number; total: number | null }
  | { jobId: string; type: 'log'; level: 'info' | 'warn'; message: string }
  | { jobId: string; type: 'step'; /* ... */ };  // only for move, see move.md
```

- Stage order for install matches the CLI (B3): index (optional) → signature → download → verify → extract → finalize. Adopt (M2.3, `adopt.md`): verify → copy → finalize; `copy` progress is bytes.
- `progress` events are throttled to at most 10 per second per job, except that the last progress of a stage (`done === total`) is always sent. `done`/`total` are bytes for `download` and archive entries for `extract`; `total` is `null` when unknown.
- Per job the order is: `state queued`, `state running`, stage/progress/log events, then the final `state` (`succeeded`, `failed` or `cancelled`), then `rigg://changed`. A job cancelled while still queued skips `running`. A cancelled job has `error.code = 'cancelled'`.
- After every finished job (succeeded, failed or cancelled), also emit `rigg://changed` with `{ toolchains: ToolchainId[] }`, so the UI rescans what changed (the shared toolchains context refreshes; Global tools refreshes when `node` changes).

## Behaviour notes (as implemented)
- `toolchain` is a plain string in Rust. Anything other than `node` becomes a job that fails with `unsupported` (`adopt` for node is real since M2.3, see `adopt.md`) (it still goes through the queue and emits events). Each known toolchain has its own lane, so a blocked node job never delays another toolchain.
- `busy` is decided at `start_job`: the same install spec (compared normalized: `" 22 "` equals `22`) while one is queued or running; for the other kinds, a byte-identical request. Different specs queue up and run in order; an install of a version that is already present finishes with `alreadyInstalled: true`.
- `uninstall.version` and `set-default.version` go through the same matching as the CLI, so `22` or `lts/*` work as well as an exact version.
- Install on success also sets the global default when none exists (`setAsDefault`) and refreshes the shims; a shim problem is a `log` event with level `warn`, not a failure.
- `resolve_spec` args are `{ toolchain, spec }`; `reason` is omitted when a version was found. Non-node toolchains return `version: null` with a reason.
- Error codes: Io/Config -> `io`; Download or an unparsable index -> `network`; bad OpenPGP signature -> `signature`; SHA-256 mismatch or missing sums entry -> `checksum`; archive problems -> `extract`; no release matches -> `no-match`; empty spec -> `invalid-spec`. `message` is the CLI's sentence; `hint` is a pasteable command where one exists.

## Rust implementation notes
- Put a `jobs` module in `rigg-core` (queue, cancellation token, event sink trait), so it's testable without Tauri. The Tauri layer adapts the event sink to `app.emit`.
- Cancellation: a shared `AtomicBool` checked between chunks in `install::http` and between entries in `install::extract`.
- Tests: queue ordering, per-toolchain serialization, cancel at each stage, event order, the error-code mapping for every existing core error, and `busy` when the same version is already being installed (a second request joins or is rejected; pick reject, with `busy`).

## UI implementation notes
- A `jobs` store (context) that subscribes to `rigg://job` and keeps `JobSummary` + live stage/progress per job; in the browser it uses a fake job runner that replays a realistic event sequence (for `npm run dev` and tests).
- Components: `InstallDialog` (spec input with presets: LTS, Latest, a line from the timeline; a live `resolve_spec` preview "Will install v24.22.3"), `JobProgress` (stage stepper + bytes), and a toast/notice area for finished jobs.
- Enable the Node actions on the Toolchains page: Install version, Install latest LTS, Uninstall (confirm dialog; is-default refusal shows the hint), Set default. Others stay disabled with their milestone tooltip.
