# Updating rigg: contract

Status: v1, 2027-01-02. Implement test-first. Change this file before changing either side.

The app downloads a new version in the background and installs it only when the user presses **Restart**. The app and the `rigg` command always update together (`installer.md`, `/UPDATE`). PATH, Node.js versions and settings stay as they are.

## Rules

- Built on `tauri-plugin-updater`, called from Rust only; the window gets no updater permission.
- Source: `https://github.com/surajbalwani/rigg/releases/latest/download/latest.json`. GitHub's "latest" skips pre-releases, so releases are drafted as normal ones.
- Every download is checked against the public key in `tauri.conf.json` (`plugins.updater.pubkey`). No key there: updates are `off`. This key is not code signing.
- `off` in debug builds, in developer mode, and without a key. Then nothing is ever sent.
- Automatic (the default): check 10 seconds after start and every 24 hours, and download what is found. `config.toml`: `[updates] auto = false` turns both off; then only **Check for updates** checks, and **Download** downloads.
- A failed automatic check is silent (state goes back to `idle`). A failed check or download the user asked for is `failed` with the reason.
- Restart is refused with a reason while a job is queued or running.

## Commands

| Command | Args | Returns |
|---|---|---|
| `update_status` | none | `UpdateStatus` |
| `update_check` | none | `UpdateStatus` at once; the rest comes as events |
| `update_download` | none | `UpdateStatus` at once |
| `update_restart` | none | nothing: the app closes, updates and opens again. Rejects with a sentence |
| `update_set_auto` | `{ auto: boolean }` | `UpdateStatus` |

Event `rigg://update`, payload `UpdateStatus`, on every change.

```ts
interface UpdateStatus {
  current: string;            // "0.1.0"
  auto: boolean;
  state:
    | { kind: 'off' }
    | { kind: 'idle'; checked: boolean }   // checked: a check since start found nothing newer
    | { kind: 'checking' }
    | { kind: 'available'; version: string }
    | { kind: 'downloading'; version: string; percent: number | null }
    | { kind: 'ready'; version: string }
    | { kind: 'failed'; message: string };
}
```

## UI

- Sidebar, at the bottom, only when `ready`: "0.2.0 is ready", "Takes a few seconds", a plain **Restart** button. Nothing for any other state.
- Settings, a section "Updates": the version, one line for the state, one button that fits it (**Check for updates**, **Download**, **Restart**, **Try again**), **What's new** (opens the release page through a fixed address, command `open_release_notes`) when a version is known, and the switch "Download updates by itself". When `off`: the version and "This copy doesn't update itself."
- These buttons work before the app is on PATH too: updating the app does not need PATH.
- A refused restart shows its reason next to the button.

## Release side

`release.yml` builds with the private key from the secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, only in the step that builds, and adds the `.sig` and a `latest.json` (version, notes, date, `windows-x86_64` with the signature and the address of the installer in that release). A tag is refused while the public key is empty. Without the secrets a rehearsal still builds, without update files.
