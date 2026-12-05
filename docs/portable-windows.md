# MacroLoom portable Windows guide

MacroLoom records mouse and keyboard actions and replays them in ordinary Windows
applications. This review build supports Windows 11 x64.

## Extract and launch

1. Extract the entire ZIP using **Extract All** in File Explorer. Keep its files
   together in a folder you can write to, such as a folder under Documents.
2. Open the extracted `MacroLoom` folder and launch `MacroLoom.exe`. Do not run
   it from inside the ZIP. MacroLoom has no setup executable and needs no Node.js,
   Rust, compiler, SDK, or other development tools on your computer.
3. MacroLoom creates `macros` beside `MacroLoom.exe` on first launch. That directory
   remains the recording location when you launch using a shortcut or a different
   working directory. Move the entire app folder if its location is unwritable;
   MacroLoom does not silently move recordings to another directory.

This review executable is unsigned. Windows may show an unknown-publisher or
SmartScreen warning, and managed computers can block it. A signature is not
included in this review build. Only run a copy obtained from a source you trust;
ask your administrator if your computer's policy blocks it. The SHA-256 checksum
distributed beside the ZIP detects a changed download when compared with the
trusted review source; it does not establish a verified publisher identity.

## WebView2 prerequisite

MacroLoom uses the Microsoft Edge WebView2 Runtime to display its interface.
Windows 11 normally includes it, but availability varies with the machine's
configuration. Having the Edge browser installed is not a substitute for the
WebView2 Runtime.

If MacroLoom cannot launch because WebView2 is missing, close it, visit
[Microsoft's WebView2 download page](https://developer.microsoft.com/en-us/microsoft-edge/webview2/),
and install the **Evergreen WebView2 Runtime**. The Evergreen Bootstrapper needs
an internet connection. For an offline machine, obtain the **Evergreen Standalone
Installer, x64** on another computer and transfer it. Follow Microsoft's prompts,
then launch MacroLoom again. This is a separate Microsoft rendering prerequisite,
not a MacroLoom installer. If installation is restricted, ask your administrator.

Once the runtime is present, recording, saving, and playback work offline without
a cloud account. Normal use requires no VM software, enabled hypervisor feature,
or firmware virtualization changes. Microsoft's Evergreen runtime can update
separately from MacroLoom.

See [Microsoft's runtime distribution guidance](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)
for runtime availability, installation, and detection details.

## Record, save, and play

1. Open the target application at the same privilege level as MacroLoom and put
   its window where you want it. Start with an ordinary text editor and harmless
   sample text.
2. Press and release **F9** to record. Perform your actions, including a click into
   the intended target field if playback needs to focus it.
3. Press and release **F8** to stop. Wait for the recording to save and appear in
   the library. An empty recording creates no saved macro. If saving fails, keep
   MacroLoom open, restore write access, and use **Retry**. **Discard** deliberately
   abandons the unsaved recording.
4. Select the saved macro. **Configure** changes its name, speed, and repetition.
   Restore the target window and focus, then press and release **F10** to play.
   **F8** stops playback, including waits and repeat intervals. The toolbar also
   offers Record, Play, and Stop. Resolve any shortcut conflict reported by the
   app before relying on a shortcut.
5. Close and reopen MacroLoom to confirm saved recordings remain in the library.

Playback shares the Windows cursor, keyboard, and focused application with you.
Physical input remains enabled; moving the mouse, typing, or changing focus can
interfere. You cannot work independently elsewhere on the same desktop during
playback, including on another monitor. MacroLoom does not provide background or
independent ghost-pointer input.

Mouse events use physical pixels within identified monitors. Keep required
resolution, scale, landscape/portrait orientation, keyboard layout and target
controls compatible with the recording. Monitor placement and numbering may
change, and unused screens may be turned off without a warning. Keyboard-only
scripts have no display prerequisite. Missing/ambiguous required displays stop
playback; an invalidated map still unverifiable at dispatch also stops with cleanup.

Older mouse scripts need a one-time assignment per script: select the script,
choose **Assign monitors**, explicitly choose each required monitor, then select
**Save assignments**. The original bytes are retained under `macros/.originals/`
before conversion. Cancel or a failed conversion preserves the original. These
backup files are not loaded as duplicate library entries. Back up that subdirectory
with the rest of `macros`; do not rename backups to active JSON files in the
library. See the [ML-62 specification](specs/ML-62-playback-display-changes.md).

An elevated target can reject input from an ordinary application. MacroLoom
records typed input during an explicitly started recording and does not
automatically exclude password fields. Keep sensitive input out of recordings.

## Back up, move, upgrade, and remove

Close MacroLoom before copying its files. Back up the entire `macros` directory;
each recording is a local JSON file. Moving the entire extracted app folder keeps
those recordings with the app.

For an upgrade, close MacroLoom, back up `macros`, and extract the new ZIP into a
separate writable folder. Copy your recordings into the new app's `macros`
directory. Keep the old folder and backup until you have launched the new copy
and verified its recordings. Avoid overwriting an existing installation folder
or merging two libraries with conflicting filenames. There is no automatic
updater in this release.

Macro files stay beside the executable, but WebView2 may write per-user browser
data and caches outside that folder, such as under Local AppData. This is not a
zero-footprint application. Closing MacroLoom and deleting its app folder removes
that copy and its adjacent recordings; it does not promise removal of per-user
runtime data. Preserve a recording backup before removing the folder. WebView2
is shared with other applications and need not be removed with MacroLoom.
