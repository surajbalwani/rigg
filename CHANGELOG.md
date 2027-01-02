# Changelog

What changed in each version of rigg, newest first. The release notes on GitHub are taken from here.

## Unreleased

- Projects: pick the folders your code is in to see which Node.js each project needs. Install everything that is missing with one button, or change a project's version.

## 0.1.0

The first release, a preview for Node.js on Windows.

- Install Node.js versions side by side, without administrator rights. Every download is checked against the signed checksums from nodejs.org.
- Set a default version, or pin one per project. `node`, `npm` and your global tools follow the project you are in, in every terminal and editor.
- Bring the Node.js you already have into rigg, with its global tools, from the Node.js installer, nvm-windows, Volta, fnm, Scoop or Chocolatey.
- See the other toolchains on your PC, such as .NET, Python, Rust and Go. rigg only shows them for now.
- Doctor finds PATH problems and says how to fix them.
- One installer for the app and the `rigg` command. Uninstalling removes both, along with the Node.js versions rigg installed.

Good to know:

- This is a preview: commands, settings and file formats can still change.
- The installer is not signed yet, so Windows may warn you about an unknown publisher. Check the file against `SHA256SUMS.txt` before you run it.
- For 64-bit Intel and AMD PCs.
