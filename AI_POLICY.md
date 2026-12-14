# AI policy

AI-assisted contributions are welcome. This page says what we expect when you use AI tools for a pull request or an issue. It adds to [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md).

## Say so in the pull request

If AI tools helped with a pull request, say which tools and for what in the "AI assistance" section of the template. "None" is a fine answer. Disclosure is not a mark against you. It tells the reviewer where to look closely.

## You are responsible for every line

The person who opens the pull request owns it. Before you open it:

- Read and understand every line.
- Run the code and the tests yourself.
- Be ready to explain any part of it, and why you chose it, in review.

If you cannot explain a change, or your answers to review questions are pasted from a model, the pull request will be closed.

## The usual rules still apply

- **Tests first.** Red, then green, then refactor, as in CONTRIBUTING.md. Tests the AI wrote still have to fail for the right reason.
- **DCO sign-off.** The `Signed-off-by` line is your own statement that you have the right to submit the change under GPL-3.0. A tool cannot make that statement for you, so a commit signed off by or for an AI agent is not accepted.
- **`pwsh scripts/check.ps1` must pass.**

## What we do not want

- Bulk or drive-by pull requests produced by an AI with no human who understands them. Unattended agents that open pull requests or comment on their own are not allowed.
- Issues that say "an AI found this" without a human reproducing the problem and describing it in their own words.
- Security reports that were not verified. If an AI tool helped you find a vulnerability, confirm it yourself first, then report it privately as described in [SECURITY.md](SECURITY.md). Do not post it as a public issue.

Pull requests and issues that break this policy may be closed without further discussion.

## Tooling

If you use Claude Code, Codex, GitHub Copilot or Gemini CLI, the repository's hook configs (`.claude/settings.json`, `.codex/hooks.json`, `.github/hooks/tdd-guard.json`, `.gemini/settings.json`) turn on the same test-first guard (`scripts/tdd-guard.mjs`), which blocks source edits until a test has changed. The Claude Code hook is the tested one; the other three are new, so please open an issue if one misbehaves. Other tools get the rules from [AGENTS.md](AGENTS.md).
