// Package and version validation for npm globals. It mirrors the core (docs/api/global-tools.md, "Actions"),
// so the form refuses early with the same rules. No imports: the browser fake job runner uses it too.

/** npm's package name rules, length <= 214. Returns the reason, or null when fine. */
export function validatePackageName(input: string): string | null {
  const name = input.trim();
  if (name === '') return 'Enter a package name.';
  if (name.length > 214) return 'A package name can be at most 214 characters.';
  if (!/^(@[a-z0-9][a-z0-9._~-]*\/)?[a-z0-9][a-z0-9._~-]*$/.test(name)) {
    return 'Use a lowercase npm package name, such as typescript or @angular/cli.';
  }
  return null;
}

/**
 * No whitespace, none of `& " % ;` or a backtick, at most 100 characters. Empty means latest.
 * Semver range characters (`^ ~ < > = | *`) are fine: npm never runs through a shell.
 */
export function validateSpec(input: string): string | null {
  const spec = input.trim();
  if (spec.length > 100) return 'A version can be at most 100 characters.';
  if (/\s/.test(spec) || /[&"%;`]/.test(spec)) {
    return 'A version cannot contain spaces or any of & " % ; `. Try 5.9.3, ^5 or latest.';
  }
  return null;
}
