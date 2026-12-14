import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';
import jsxA11y from 'eslint-plugin-jsx-a11y';
import prettier from 'eslint-config-prettier';

export default tseslint.config(
  { ignores: ['dist', 'coverage', 'src-tauri', 'node_modules'] },
  {
    files: ['**/*.{ts,tsx,js}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommended,
      reactHooks.configs.flat.recommended,
      reactRefresh.configs.vite,
      jsxA11y.flatConfigs.recommended,
    ],
    languageOptions: { globals: { ...globals.browser } },
  },
  {
    // Config files run in Node.
    files: ['*.config.{js,ts}'],
    languageOptions: { globals: { ...globals.node } },
  },
  {
    // Test files are never hot-reloaded, so Fast Refresh's "only export components" does not apply.
    files: ['**/*.test.{ts,tsx}', 'src/test/**'],
    rules: { 'react-refresh/only-export-components': 'off' },
  },
  {
    // TODO(review): these modules export a React context or hook (or a constant table) next to their
    // components. Splitting each into its own file is a pure move, but touches many imports; until then
    // a change here costs a full reload instead of a hot update in `npm run dev`. Nothing else is off.
    files: [
      'src/state/{jobs,setup,toolchains}.tsx',
      'src/components/ToolchainLogo.tsx',
      'src/pages/pages.tsx',
      'src/pages/toolchains/{Detail,LifecycleTimeline}.tsx',
    ],
    rules: { 'react-refresh/only-export-components': 'off' },
  },
  // Always last, so ESLint never fights Prettier over formatting.
  prettier,
);
