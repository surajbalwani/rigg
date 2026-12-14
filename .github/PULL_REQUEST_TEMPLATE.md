## What and why

<!-- What does this change, and why? Link the issue if there is one. -->

## AI assistance

<!-- Which AI tools did you use, and for what (for example tests, implementation, docs)? Write "none" if you used none. You must understand and be able to explain every line. -->

See the [AI policy](../blob/main/AI_POLICY.md).

## Checklist

- [ ] Tests were written first (red, then green, then refactor), and every new error path has a test
- [ ] `pwsh scripts/check.ps1` passes (it runs everything CI runs)
- [ ] The contract in `docs/api/` is updated first if the Rust and UI sides are affected
- [ ] Tests use a temp `RIGG_HOME` and never touch the real PATH, registry, or installed tools
- [ ] Every commit is signed off (`git commit -s`, see "Sign off your commits" in CONTRIBUTING.md)
- [ ] Screenshots or a short recording are attached for UI changes

## Screenshots

<!-- Delete this section if the change has no UI. -->
