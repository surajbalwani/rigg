# M0 spike results

Date: 2026-11-21
Machine: Windows 11 Home Single Language, `Microsoft Windows [Version 10.0.26300.9974]`; Intel Core i9-13980HX (13th Gen); Rust 1.100.0; Node 26.13.1 (`C:\Program Files\nodejs`); Defender on, Smart App Control off.
Build: release profile (`cargo build --release -p rigg-shim -p rigg-bench`). All numbers below were measured in this run.

## 1. Workspace checks

| Check | Result |
|---|---|
| `cargo fmt --all --check` | PASS |
| `cargo clippy --workspace -- -D warnings` | PASS |
| `cargo test --workspace --exclude rigg-app` | PASS: rigg-core 59 passed, 0 failed, 2 ignored; other crates have 0 tests |
| `cargo build -p rigg-app` | PASS |
| `npm run build` (app/) | PASS |

## 2. M0 criteria (SPEC section 5)

| Criterion | Verdict | Evidence |
|---|---|---|
| Shim startup: median added latency < 5 ms over real node, warm, 1000 runs | **FAIL** | `node -e 0`: +10.41 ms p50 (run 1), +10.72 ms p50 (run 2). The shim's own cost (no-op child) is +7.4 to +8.5 ms. |
| Shim startup: cold (first run after reboot / cache flush) | NOT RUN | No reboot or cache flush. The "first" column in the tables below is only the first run after process start, and is noisy (run 1: 141 ms; run 2: 43 ms). |
| Ctrl+C: child dies when shim is killed, no orphans | PASS | node pid gone 3 ms after TerminateProcess(shim) |
| Ctrl+C: exit codes and output identical to direct (incl. 0xC000013A, 42, 1, 0xDEADBEEF, 0) | PASS | 5 of 5 exit-code checks match exactly |
| Ctrl+C: Ctrl+Break, default handler and SIGBREAK handler (exit 7) | PASS | exit codes and output identical to direct |
| Ctrl+C: real Ctrl+C against a long loop, dev server, interactive prompt | NOT RUN | Needs a real console and a manual run. The harness covers Ctrl+Break and exit codes only. |
| `process.execPath` is the real install | PASS | `...\home\versions\node\26.13.1\node.exe` (junction path, not the shim path) |
| npm, npx via shim | PASS | `npm --version` and `npx --version` both 11.20.0, about 170 ms; `npm config get prefix` matches direct; `npm run` script sees the same node |
| corepack | NOT RUN | Not covered by the harness. |
| node-gyp native addon build | PASS | `npm install --build-from-source bufferutil`: exit 0, `bufferutil.node` built and loads, 3.7 s |
| No-admin junctions | PASS (partly) | Create 0.23 ms; 100 switches mean 0.37 ms, p95 0.49 ms, max 0.62 ms; 0 wrong targets; process not elevated. Not verified on a fresh Windows profile, only this user account. |
| Download and verify (index, parallel, resume, SHASUMS256 + GPG, extract, `node -v`) | PASS | See section 5. Resume is covered by the unit test `resumes_from_partial_files` (in the 59 passing); the real run used a clean cache. |
| Decision | NOT MADE | Left to the project owner. See section 7. |

Harness summary: 15 passed, 1 failed (the startup check).

## 3. Startup benchmark (1000 interleaved runs per series, milliseconds)

Run 1 (part of `rigg-bench all`, `docs/bench/m0-startup.json`):

| series | min | p50 | p95 | p99 | max | first |
|---|---|---|---|---|---|---|
| node direct | 23.22 | 26.73 | 30.06 | 32.36 | 36.33 | 28.74 |
| node via shim | 32.71 | 37.14 | 41.57 | 45.85 | 188.68 | 141.29 |
| noop direct | 4.15 | 4.59 | 6.22 | 7.17 | 10.07 | 70.58 |
| noop via shim | 10.68 | 12.00 | 16.07 | 20.51 | 34.00 | 126.92 |
| node via junction path | 26.00 | 29.36 | 33.11 | 34.91 | 43.49 | 33.37 |
| shim exit-early | 4.40 | 5.00 | 6.80 | 7.73 | 9.61 | 110.64 |

Added latency (shim minus direct): node p50 10.41 / p95 11.52 / p99 13.49; noop (shim's own overhead) p50 7.41 / p95 9.84 / p99 13.34; shim vs junction-path node p50 7.78 / p95 8.47 / p99 10.93.

Run 2 (`rigg-bench startup --runs 1000 --out docs/bench/m0-startup-run2.json`):

| series | min | p50 | p95 | p99 | max | first |
|---|---|---|---|---|---|---|
| node direct | 23.82 | 27.69 | 34.70 | 39.78 | 681.54 | 30.65 |
| node via shim | 32.96 | 38.42 | 45.88 | 52.63 | 791.01 | 42.79 |
| noop direct | 4.27 | 4.82 | 9.07 | 10.89 | 137.23 | 8.70 |
| noop via shim | 10.65 | 13.31 | 19.69 | 25.35 | 146.93 | 13.95 |
| node via junction path | 26.24 | 30.46 | 37.08 | 41.27 | 3789.64 | 31.27 |
| shim exit-early | 4.58 | 5.32 | 9.38 | 15.20 | 187.34 | 10.79 |

Added latency: node p50 10.72 / p95 11.18 / p99 12.85; noop p50 8.49 / p95 10.61 / p99 14.47; shim vs junction-path node p50 7.95 / p95 8.79 / p99 11.36.

Stability: the p50 added latency agrees within 0.3 ms between runs (10.41 vs 10.72). Absolute p95/p99/max are noisier in run 2 (background activity, a 3.8 s outlier on the junction series). Both runs miss the 5 ms target by about 2x.

Note on the harness's `shim exit-early` series: it is the shim exiting before spawning, about 5.0 to 5.3 ms against a bare no-op of about 4.6 to 4.8 ms. So process creation of the shim itself costs about 0.5 ms; the other ~7 to 8 ms is spent after it starts (resolve, job object, spawn, wait, teardown).

## 4. Nested-call measurement (is the shim cost paid per typed command or per nested call?)

Setup: temp project outside `%TEMP%\rigg-bench` with `package.json` script `"loop": "node loop.js"`. `loop.js` runs `child_process.execFileSync('node', ['-e','0'])` 200 times (plain `node`, resolved from PATH), and prints its own wall time. Whole thing run with `npm run loop`. Shim mode: `%TEMP%\rigg-bench\home\shims` first on PATH, `RIGG_HOME` set as the harness does. Direct mode: `C:\Program Files\nodejs` first on PATH, no shim. 3 alternating repetitions.

Inside the shimmed `npm run`, PATH starts with `...\home\versions\node\26.13.1` and then `...\home\shims`, and `where node` lists the version dir first. So nested `node` calls resolve to the real node.exe (through the junction), not the shim. `process.execPath` in a nested call is the version-dir path. This confirms the shim prepends the real version dir (shim main.rs:185-193).

| mode | per-nested-call (loop.js) | whole `npm run loop` (200 calls) |
|---|---|---|
| direct (real node, Program Files path) | 31.81 / 31.86 / 31.73 ms | 6977 / 6795 / 6772 ms |
| via shim (nested calls bypass the shim) | 34.76 / 34.97 / 35.60 ms | 7197 / 7256 / 7400 ms |

Difference: about +3.1 ms per nested call, and about +0.3 to +0.6 s once for the whole `npm run` (that one-off includes the shimmed `npm` and the outer `node loop.js`, i.e. the shim cost paid once per typed command).

The +3 ms per nested call is **not** shim overhead. Control with no shim at all, only the junction-path directory first on PATH versus the Program Files directory first:

| PATH order, no shim | per-nested-call (3 runs) |
|---|---|
| junction version dir first | 33.95 / 33.58 / 33.29 ms |
| `C:\Program Files\nodejs` first | 31.95 / 36.92 / 30.57 ms |

So launching node through the junction path costs about 2 to 3 ms more per start than launching it from the real path, with and without the shim (matches the startup tables, where node via junction path is +2.6 to +2.8 ms p50 over direct). The control is noisy (one 36.9 ms outlier), so treat the junction penalty as roughly 2 to 3 ms, not an exact figure. Net: nested node calls do not pay the shim's ~8 to 10 ms.

Caveat: this only covers children that look up `node` on PATH. Anything that re-invokes `node` by an absolute path to a shim, a tool that rewrites PATH, or a process started from a different shell that has only the shims directory on PATH (e.g. an IDE launching `node` directly) pays the full shim cost on every call.

## 5. Install end to end

`cargo test -p rigg-core install_real -- --ignored --nocapture` (temp RIGG_HOME, clean cache, real nodejs.org):

| stage | time |
|---|---|
| index fetch | 320.5 ms |
| signature check (fetch SHASUMS256 + .sig, verify) | 103.8 ms |
| download (36.0 MB, strategy Parallel(4)) | 5.641 s (6.4 MB/s) |
| sha256 | 589.1 ms |
| extract | 3.435 s |
| total test time | 12.67 s |
| `node -v` | `v24.22.3` |
| signed by key | `5BE8A3F6C8A5C01D106C0AD820B1A390B168D356` |

Test result: ok. The test installed to a temp directory that the test harness removes itself.

## 6. Code spot-checks

| Claim | Verdict | Location |
|---|---|---|
| Job object uses `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` | TRUE | `crates/rigg-shim/src/win.rs:9` (constant 0x2000), set at `win.rs:89` via `SetInformationJobObject`. Child is assigned to the job at `crates/rigg-shim/src/main.rs:215-217`. |
| ...but the flag is cleared after a normal child exit | TRUE (detail worth knowing) | `win.rs:113-115` (`release` -> `set_kill_on_close(false)`), called at `main.rs:225-228`. So kill-on-close only protects the shim-killed case; descendants that outlive the child on a normal exit are left running on purpose. |
| Exit code passed as raw u32 | TRUE, by round-trip | `main.rs:230-233` returns `status.code()` (i32 reinterpretation of the u32), and `std::process::exit(run())` at `main.rs:22` casts back. Verified empirically: 0xC000013A and 0xDEADBEEF came back unchanged. It is not an explicit `u32` in the code; it relies on that wrap. Fallback is `1` when no code is available. |
| Ctrl+C: shim ignores it via a console handler | TRUE | `win.rs:47` (extern), handler installed at `win.rs:67`. Only Ctrl+Break is tested automatically; real Ctrl+C is NOT RUN. |
| Signature verified before SHA-256 is trusted | TRUE | `crates/rigg-core/src/install/mod.rs:171-177`: fetch SHASUMS256.txt and .sig, `verify::verify_node_signature` at line 174 (`verify.rs:79-111`, tries 29 embedded keys, errors if none match), and only then `expected_hash` at line 177 is read from the verified text. The archive hash comparison is at `mod.rs:188` (cached) / `mod.rs:250-251` (`check_archive_hash`). Fails closed if no key matches. Not checked: key expiry or revocation (a known limitation). |
| Zip-slip guard | TRUE | `crates/rigg-core/src/install/extract.rs:18-31` (`safe_relative` rejects absolute paths, `:`, `..`, non-normal components), applied per entry at `extract.rs:51`. Unit tests `extract.rs:131-139` and `rejects_zip_slip_and_leaves_nothing` at `extract.rs:166` (passed). |
| `rigg-bench cleanup` never recurses into junctions | TRUE | `crates/rigg-bench/src/common.rs:116-141` (`safe_remove_tree`): `symlink_metadata` at line 117, and if `FILE_ATTRIBUTE_REPARSE_POINT` is set it unlinks only the link (`remove_junction` at :124, fallback `remove_dir`/`remove_file`, both non-recursive) and returns before any `read_dir`. `platform::remove_junction` (`windows.rs:254-258`) refuses non-junctions. Confirmed in practice: `cleanup` ran, the temp dir is gone, and `C:\Program Files\nodejs\node.exe -v` still prints `v26.13.1` with its files intact. `setup` also uses `safe_remove_tree` (`common.rs:~170`) so re-running setup is safe too. |

## 7. What the numbers say

Facts only, no decision.

- The shim adds about 10.4 to 10.7 ms p50 (11.2 to 11.5 ms p95, 12.9 to 13.5 ms p99) to `node -e 0` on this machine, twice the 5 ms target. It was stable across two 1000-run passes. The shim's own overhead with a trivial child is about 7.4 to 8.5 ms, and about 0.5 ms of that is just starting the shim process; the remainder is its work between start and exit (resolve, job object, spawn, wait, teardown). A bare spawn-and-wait of a no-op child is the floor, but the shim is above that floor.
- The junction approach has no per-launch overhead of its own. Launching node through a junction path costs about 2.6 to 2.8 ms p50 more than the real path (and this shows up on nested calls too), which is a property of the path, not of the shim.
- Per typed command, the shim cost is paid once for each shim executable that actually runs (for example `npm` and the `node` it launches count separately if both are shims, though inside `npm` the shim puts the real version dir first on PATH). Nested `node` calls made from inside a shim-launched process do not pay it: in the 200-call loop, they cost the same as direct apart from the ~3 ms junction-path effect.
- Shim cost is paid on every call in contexts where the shims directory is what is on PATH, i.e. any process not started from inside a shim-launched process (new terminal tabs, IDE or CI launches, Makefile-style loops started from a plain shell).
- Correctness side: exit codes (including NTSTATUS values), Ctrl+Break, kill-on-close, `process.execPath`, npm/npx, native addon builds all behaved identically to direct. Nothing found there argues against shims on correctness.
- Junction switching: about 0.4 ms mean, no elevation. The cost is that selection is per user (or per terminal via PATH), not per project and directory.
- Not measured: cold start after reboot, real Ctrl+C on a dev server and interactive prompt, corepack, behavior with a corporate AV or a different Defender configuration, a fresh Windows profile.
- Install pipeline: signature check 0.1 s, download 5.6 s for 36 MB, extract 3.4 s; the signature is verified before any hash is trusted.

## 8. Differences from earlier runs

- None of the numeric figures from earlier runs were wrong. An earlier run measured "+11.4 ms p50 / +13.5 p95 / +18.2 p99"; here the same figure measured +10.4 to +10.7 p50, +11.2 to +11.5 p95, +12.9 to +13.5 p99 (p99 is lower than the earlier 18.2 ms, so that figure was likely noise).
- "Exit code passed as a raw u32" is true in effect but not explicit in the code: it is an i32 round-trip (`status.code()` then `process::exit`). It works, and was verified with 0xC000013A and 0xDEADBEEF.
- Kill-on-close is deliberately disabled once the child exits normally (`win.rs:113`, `main.rs:225-228`). This is not wrong, but the shorthand "child dies when shim dies" applies only to abnormal shim termination.
- The 15/16 pass count includes tests that only cover Ctrl+Break and exit codes; the SPEC's Ctrl+C-with-dev-server and interactive prompt cases are not automated, and "cold start" and corepack were not run.
- The harness's `node vs node-via-junction-path` line is really shim minus junction (the label reads like the opposite).
