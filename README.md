# MacroLoom

MacroLoom is a Windows desktop application for recording mouse and keyboard actions across ordinary applications and replaying them as reusable macros. Record a sequence, save it locally, then select and play it whenever the task needs repeating. The library supports naming, playback speed, repetition, and deletion.

The initial release targets Windows 11. See the [product requirements](docs/agents/PRD.md) for the feature scope and design decisions.

## Project layout

- `app/` contains the Tauri/Rust backend and React/TypeScript frontend.
- `docs/` contains product, engineering, and validation documents.

## Develop on Windows 11 x64

Follow the [pinned toolchain and dependency setup](docs/agents/quality-gate.md#reproducible-setup), including the [Tauri 2 Windows prerequisites](https://v2.tauri.app/start/prerequisites/) (Rust with the MSVC target, Microsoft C++ Build Tools, and WebView2). Install frontend dependencies from the repository root:

```powershell
npm.cmd --prefix app ci
```

**Recommended: run the full desktop app** from the repository root:

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
npm.cmd --prefix app run tauri -- dev
```

This starts Vite, compiles the Rust backend, and opens the Tauri application
window. From `app/`, the equivalent command is `npm.cmd run tauri -- dev`.

For a **browser-only frontend preview**, run from the repository root:

```powershell
npm.cmd --prefix app run dev
```

Open `http://127.0.0.1:1420` in your browser. This starts Vite only; native backend
features require the full desktop app.

To build an executable with the frontend embedded, run from `app/`:

```powershell
npm.cmd run tauri -- build --no-bundle
```

The executable is written to `app/src-tauri/target/release/macroloom.exe`, relative to the repository root.

## Portable Windows review ZIP (ML-24)

After the pinned development setup, run from the repository root on Windows:

```powershell
npm.cmd --prefix app run package:portable
```

From Git Bash, run `bash ./build-package.sh` from the repository root.

This builds the production frontend and the locked, offline Windows x64 Rust
release, with no installer. It uses fresh staging and an explicit file allowlist
to produce these review artifacts in `dist/portable/`:

- `MacroLoom-0.1.0-windows-x64.zip`, containing `MacroLoom/MacroLoom.exe` and
  `MacroLoom/README.txt` (the [portable-use guide](docs/portable-windows.md)).
- A matching `.zip.sha256` checksum.
- A `.zip.json` build manifest recording the source commit, dirty-worktree status,
  target, artifact checksum, and checksums of packaged files.

The executable embeds the production frontend and statically links the MSVC
runtime through Tauri's release build. WebView2 remains a separately installed
prerequisite. Tauri resource/sidecar declarations fail packaging until their files
are explicitly audited for the package. Existing macros, debug symbols, and
development/check executables are never copied from the build directory.

The package is unsigned and intended for review. Generation does not establish
clean-machine acceptance or publish a GitHub Release. Publication takes an
exclusive lock and snapshots the previous ZIP, checksum, and manifest before
replacing any file. A later rename failure rolls back completed replacements;
if Windows also denies rollback, the error identifies retained recovery copies
and their journal. Use new outputs only after the command succeeds. These stable
file paths are replaced individually, so readers must wait for completion rather
than reading during publication. See the validation guide for recovery steps.
A dirty manifest identifies an uncommitted review build; rebuild from
the accepted commit for a public release. ZIP timestamps are not normalized, so
repeatable contents do not imply byte-identical ZIPs.

Before acceptance, follow the [ML-24 validation checklist](docs/validation/ML-24-portable-windows-zip.md)
on a clean Windows 11 x64 physical machine or VM. The guide covers writable
extraction, WebView2 remediation, shared input, local storage/cache behavior,
backups, and upgrading into a separate folder.

## Display-aware playback (ML-62)

[ML-62 playback](docs/specs/ML-62-playback-display-changes.md) binds mouse events
to physical display identities and positions within those displays. Required
monitors may move or be renumbered; changes to unused monitors do not warn or stop
playback. Required resolution, scale and landscape/portrait orientation must match.
Keyboard-only macros have no display prerequisite.

For an older script, select **Assign monitors** in the library and explicitly
choose the current monitor for each recorded display. **Save assignments** keeps
an exact original copy under `macros/.originals/`, then atomically converts the
script. Cancel leaves the original unchanged. After saving, start playback as
usual. Missing/ambiguous required monitors and unverifiable targets stop playback
with input cleanup. Keep target controls at their recorded positions within the
monitor; MacroLoom does not move application windows.

## Global controls (ML-48)

Current global controls are **F9 Record**, **F10 Play**, and **F8 Stop**. Select a
saved macro, focus the target application, then press and release bare F10. Play
uses the selection at release and the saved speed/repeat settings, without a
countdown or focus change by MacroLoom. Include any target-focus click in the
recording. Holding F10 never starts additional sessions; modified F10 passes
through. No selection produces `Select a macro to play`. Conflicts appear with
**Retry shortcuts**; toolbar Play still works when global Stop is available.
See the [ML-48 behavior specification](docs/specs/ML-48-global-play.md) and
[validation checklist](docs/validation/ML-48-global-play.md).

## Saved macro library (ML-13)

The desktop window loads version-one JSON macros from `macros` beside the running
executable, independently of the launch working directory. Valid entries appear
progressively, newest first, with stable-ID selection. Invalid files remain
untouched and produce individually dismissed toasts naming the file and failing
field or part. Temporary `.json.tmp` files are ignored. Event data loads on demand;
external file changes require a restart before Configure or Play can proceed.

Three example JSON files are available in [docs/samples/macros](docs/samples/macros).
To restore them to the default development executable's library after cleaning the
build directory, run from the repository root:

```powershell
New-Item -ItemType Directory -Force app/src-tauri/target/debug/macros
Copy-Item docs/samples/macros/*.json app/src-tauri/target/debug/macros
```

The examples display durations of 5, 12, and 24 seconds and cover keyboard input,
dragging, and scrolling. They load as saved data without executing their events.

Configure and Play prepare validated snapshots for their later stories. Delete
opens the [ML-12 confirmation dialog](docs/validation/ML-12-validation.md), then
permanently removes the confirmed macro's associated file and entry. It does not
read or compare file contents before deletion. Missing or locked files fail and
retain the entry. Success and error toasts dismiss automatically after four
seconds; deletion has no separate error banner or Retry control. While disk work
is pending, the banner names the macro and actions are disabled, while selection
and scrolling remain available. See [ML-21 validation](docs/validation/ML-21-validation.md).
The loader never executes saved input. Browser-only previews retain
the ML-9 controlled samples because they cannot access native storage.

In development, **Open development pane** exposes empty,
populated, saving, and logged load-failure examples, six operation-toast examples,
and a callback log in the browser preview. The development pane is omitted from production builds.

For controlled Delete examples, select a sample macro and use the toolbar Delete
button or its right-click menu. Cancel, Escape, and Close log `delete-cancelled`;
deliberate Delete logs `delete-confirmed` with the target ID. Reopen to repeat the
example; sample rows remain unchanged. Cancel initially has focus, backdrop clicks
leave the dialog open, and Tab/Shift+Tab navigate its buttons.

The ML-8 live input prototype remains available explicitly in a debug build:

```powershell
npm.cmd --prefix app run tauri -- dev --features input-prototype
```

This feature selects the prototype's native input view in debug builds. Ordinary
builds use the saved-library recording/playback workflow and F9/F10/F8 controls.
Release builds disable the prototype even if the feature is supplied. See
[ML-9 validation](docs/validation/ML-9-validation.md) for checks and scope decisions.

Before completing a code task, run `npm.cmd --prefix app run verify` from the
repository root. It fetches `origin` and runs the source-preserving quality checks.
See the [quality gate](docs/agents/quality-gate.md) for individual commands,
complexity rules, base overrides, and owner-approved exceptions.
