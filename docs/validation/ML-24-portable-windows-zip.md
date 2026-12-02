# ML-24 portable Windows ZIP validation

Scope: [issue #24](https://github.com/Dzahc/MacroLoom/issues/24), PRD sections 9–11,
and the owner-confirmed packaging decisions. Version remains `0.1.0`; public
release publication and signing are separate from this review build.

## Build and deterministic checks

From the repository root after the [pinned setup](../agents/quality-gate.md):

```powershell
npm.cmd --prefix app run package:portable
npm.cmd --prefix app run verify
```

The packaging command builds through the installed Tauri CLI with `--no-bundle`,
`--target x86_64-pc-windows-msvc`, and Cargo `--locked --offline`. It pins the build
output directory and enables Tauri's static MSVC runtime. Existing development
or release executables are not used as a fallback when building fails.

An isolated directory is populated from an explicit file allowlist. The current
application has no configured external Tauri resources or sidecars; declaring
them causes packaging to fail until the allowlist and evidence are updated.
Production frontend files are embedded by Tauri. The executable is checked for
a Windows x64 PE header and copied as `MacroLoom.exe`. The only other packaged
file is `README.txt`, copied from [the portable guide](../portable-windows.md).
The `macros` directory is created by the app, not populated by packaging.

Artifacts are written under `dist/portable/`:

- `MacroLoom-0.1.0-windows-x64.zip`
- `MacroLoom-0.1.0-windows-x64.zip.sha256`
- `MacroLoom-0.1.0-windows-x64.zip.json`

The JSON manifest records the source commit and dirty flag, build time/target,
artifact size/hash, and file inventory/hashes. `acceptance` remains
`pending-clean-machine-validation`: generating an archive is not acceptance.
Keep the manifest and checksum with the exact ZIP tested. Rebuilding can change
the ZIP hash; rerun acceptance on the replacement rather than reusing evidence.

Publication uses an exclusive `.portable-publication.lock` and creates a complete
snapshot of existing outputs in an owned `.previous-package-*` directory before
the first replacement. A detected publication error restores already replaced
files in reverse order; files without predecessors are removed. Successful
publication or rollback cleans up its snapshot and lock. Consumers must wait for
command success before reading the three stable filenames, which are replaced
individually; this provides rollback for detected I/O failures rather than one
atomic filesystem switch for concurrent readers.

If rollback itself fails, the command reports both failures and retains all
previous file copies plus `recovery.json` outside disposable build staging. Stop
packagers and release the file locks before recovering the previous set from
those copies to the journal's recorded destinations; a null backup means that
destination did not previously exist. Inspect interrupted runs before retrying:
a stale publication lock must be removed only after confirming that no publisher
is running and recovering the previous set if needed. Cleanup errors are reported
without hiding publication errors or treating a completed transaction as failed.

Automated regression coverage in `app/scripts/portable-package.test.ts` includes:

- Exclusion and preservation of private macros and symbols beside build output.
- File inventory, source/dirty provenance, and matching artifact checksum.
- Preservation of previous artifacts and removal of temporary staging when ZIP
  creation fails after writing a partial archive.
- Real Windows read handles denying checksum or manifest replacement: each
  publication fails and all three previous artifacts remain byte-identical.
- Deterministic publication/rollback checks for success, later-sidecar failures,
  a first publication without previous files, exclusive lock ownership, and
  complete recovery-copy retention if rollback is denied.
- Rejection of unsafe versions, malformed/non-x64 executable headers, version
  disagreement, and unaudited additional resources/sidecars.
- A Windows ZIP creation/extraction round trip, using paths containing spaces
  and wildcard characters, with exact extracted file and byte checks.

The small executable fixture in these packaging tests checks architecture and
archive mechanics; it does not establish that a real application launches.

## Clean Windows acceptance procedure

A clean Windows 11 x64 physical machine **or VM** is acceptable. The environment
must not have Node.js, Rust, compilers, SDKs, or development tools installed for
this workflow. A VM is a validation option; users do not need virtualization for
normal operation. Keep native-input performance/acceptance evidence from ML-23
separate. Run as an ordinary user in ordinary same-privilege target applications.

Record before testing:

| Field                                                          | Observation |
| -------------------------------------------------------------- | ----------- |
| Tester and date                                                | Pending     |
| Physical/VM, OS edition/version/build, x64                     | Pending     |
| CPU/RAM, display/scaling, keyboard layout                      | Pending     |
| No programming-language tools/SDKs required or installed       | Pending     |
| WebView2 runtime version and per-user/per-machine availability | Pending     |
| ZIP filename, bytes, SHA-256, source commit, dirty flag        | Pending     |
| Download/transfer method and Windows security settings         | Pending     |
| Security prompts, blocks, missing-DLL or launch diagnostics    | Pending     |
| Target application/version and evidence links                  | Pending     |

On the validation machine, use built-in PowerShell to compare the ZIP against
the trusted review checksum:

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath .\MacroLoom-0.1.0-windows-x64.zip
Get-Content -LiteralPath .\MacroLoom-0.1.0-windows-x64.zip.sha256
```

For each scenario below, record Pass/Fail, actual behavior, and a screenshot/log
or short recording. Record the exact artifact; do not replace observations with
source inspection. Leave unchecked scenarios pending until actually exercised.

- [ ] Extract the entire ZIP into a writable folder, including a path with
      spaces. Confirm it contains only `MacroLoom.exe` and the guide beneath
      `MacroLoom`, with no recordings, debug symbols, setup executable, or tools.
- [ ] Launch the extracted executable with the documented WebView2 dependency.
      The library and toolbar appear without Vite, a development server, or
      programming-language tools. Record all Windows prompts or blocks; the
      unsigned review build does not promise warning-free launch. Do not disable
      machine security protections to claim a pass.
- [ ] Confirm first launch creates `macros` beside the extracted executable.
      Open an ordinary target text editor. Use F9, record a target-focus click
      and harmless distinctive text, then F8. Wait for one saved entry and its
      adjacent JSON file. Check that no control shortcut was saved as input.
- [ ] Close MacroLoom. Restart this same extracted copy, select the saved macro,
      clear/restore the target, and use F10. Confirm the click/text replay into
      the intended target and F8 remains effective. Use no setup executable or
      cloud account. Keep display/window arrangements compatible.
- [ ] Close MacroLoom and start it by absolute path from an unrelated working
      directory, for example using a shortcut's **Start in** field. Confirm the
      same library loads. Record/save another macro and confirm it is created
      beside the executable, never under that working directory.
- [ ] Disconnect networking after WebView2 is present and repeat launch and the
      record/save/restart/play workflow. No cloud account is requested.
- [ ] Confirm the guide's runtime instructions point to Microsoft's Evergreen
      download and distinguish the runtime from Edge and development tools.
      Record runtime availability. If a missing-runtime environment is available,
      record its launch failure, follow the guide, and retry; otherwise label
      missing-runtime remediation as documentation-reviewed, not exercised.
- [ ] Confirm the runtime/cache disclosure is accurate: macro JSON stays
      app-adjacent, while WebView2 may create per-user data outside the folder.
      Record observed data location(s) without claiming zero-footprint cleanup.
- [ ] With the app closed and recordings backed up, test the documented upgrade:
      extract another copy into a separate writable folder, copy `macros`, and
      verify the saved recordings load/play there. Confirm the original folder
      and backup remain untouched. Restore compatible display/window conditions
      for playback; do not run both copies simultaneously.
- [ ] Review shared-input guidance against observed behavior: one desktop cursor
      and keyboard, ordinary target privilege, no independent manual work during
      playback. Confirm no VM software, hypervisor setting, firmware change, or
      cloud account was required by the application.

Storage failure/recovery, detailed native-input coverage, timing, and accessibility
remain governed by PRD section 11 and their existing validation records. For an
unwritable location, the app retains its adjacent storage choice and explains
how to restore write access or move the app. Do not introduce an AppData fallback
or advise elevation as the packaging fix.

## Recorded results

December 1, 2026 — publication failure follow-up:

- Before the fix,
  `node --test --test-name-pattern="Windows locked" app/scripts/portable-package.test.ts`
  failed both checksum and manifest lock cases: after `EPERM`, the ZIP had new
  bytes while one or both sidecars retained previous bytes. The regression uses
  a real Windows handle with read sharing permitted and replacement denied.
- After the fix,
  `node --test app/scripts/portable-publication.test.ts app/scripts/portable-package.test.ts`
  — **PASS**, 14 tests. Both native lock cases preserve every previous file byte;
  deterministic tests also cover first-publication cleanup, lock ownership,
  reverse rollback, continued independent restorations, and retention of all
  previous recovery copies if one restoration is denied.
- `npm.cmd --prefix app run verify` — **PASS**, exit 0, against refreshed
  `origin/develop` at `31c524695efa40260f9eb8bdd888a84ac52c983c`. All formatting,
  type/lint/build checks, 130 frontend/tooling tests, 169 Rust tests (seven
  interactive cases ignored), 33 Python fixtures, and 115 function/closure checks
  across index and worktree passed with no complexity exceptions. Log:
  `app/.quality-output/ML-24-publication-verify.log`.

December 1, 2026 — implementation workstation, not a clean acceptance machine:

- `npm.cmd --prefix app run package:portable` — **PASS**, exit 0. Production
  frontend and locked/offline Windows x64 release built successfully; ZIP,
  checksum, and manifest produced. Log: `app/.quality-output/ML-24-package.log`.
- `npm.cmd --prefix app run verify` — **PASS**, exit 0, against refreshed
  `origin/develop` at `31c524695efa40260f9eb8bdd888a84ac52c983c`. Formatting,
  TypeScript, ESLint, production build, rustfmt, Clippy, 121 frontend/tooling tests
  (including the five packaging cases), 169 Rust tests (seven interactive tests
  ignored), 33 Python fixtures, and 38 changed-function checks across index and
  worktree passed. No complexity exceptions. Log:
  `app/.quality-output/ML-24-verify.log`.
- Extracted the final ZIP into
  `app/.quality-output/ML-24 extracted package/`. Confirmed exactly
  `MacroLoom/MacroLoom.exe` and `MacroLoom/README.txt` before launch; both extracted
  file hashes match the manifest. PowerShell `Get-FileHash -Algorithm SHA256`
  independently matched the archive digest below.
- `Get-AuthenticodeSignature` reported **NotSigned**, as intended. MSVC
  `dumpbin /DEPENDENTS` listed only Windows system DLLs/API sets, including the
  Windows Universal CRT API sets; it listed no separate MSVC redistributable DLL
  or app-local WebView2 loader. This dependency inspection supplements startup
  evidence and does not replace clean-machine testing. Log:
  `app/.quality-output/ML-24-dependencies.log`.
- Launched the extracted executable through computer use. The real WebView
  rendered the toolbar and empty library from `http://tauri.localhost/`, and
  first launch created an empty adjacent `macros` directory. Host Windows display
  version: **25H2**, build **26200.9974**, x64; installed WebView2 application
  directory: **158.0.4370.45**. Development tools are present.
- The owner's existing MacroLoom instance remained running. The test copy
  correctly reported unavailable F9/F10 registrations. No recording or playback
  was started; the test copy was closed normally and confirmed absent while the
  owner's instance remained. Startup accessibility observations and the tested
  artifact identity are saved in `app/.quality-output/ML-24-startup.json`.

| Review artifact field | Value                                                              |
| --------------------- | ------------------------------------------------------------------ |
| File                  | `dist/portable/MacroLoom-0.1.0-windows-x64.zip`                    |
| ZIP bytes             | `3196417`                                                          |
| ZIP SHA-256           | `db7278ca1af20cb40c2b2f1feffadfe510a0f685ffd4cd755784184e65245d3f` |
| Source commit         | `7c0cf0671c83510d723b7df57a72e81039a7fa4f`                         |
| Source dirty          | `true` — uncommitted packaging/configuration/documentation changes |
| Executable SHA-256    | `6fd20e2af9ce3b6ab98eb1738661eb99862528fcb2da437ac5c15bcc7a20c6a0` |
| Guide SHA-256         | `ead49ed02c723542886a0b89d9ff7585d0973bdf51f60ee8841549c3bb54c249` |

Clean-machine acceptance is **pending**. The implementation workstation has
development tools and cannot establish the clean-environment criterion. No public
GitHub Release has been created by packaging. Keep ML-24 open until the clean
workflow evidence above is recorded and accepted.
