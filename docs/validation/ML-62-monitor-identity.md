# ML-62 monitor identity evidence

A disposable, read-only diagnostic tested the candidate identity on December 4, 2026. The owner requested removal of the sample code after the experiment; this
document retains its method, findings and limits. Production playback integration
is implemented; subsequent owner playback acceptance and remaining checks are in the
[ML-62 validation plan](ML-62-playback-display-changes.md).

## Method

`QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)` identified active desktop paths.
`DisplayConfigGetDeviceInfo(GET_TARGET_NAME)` supplied `monitorDevicePath`.
The candidate ID was `windows-monitor-path-v1:` plus the full SHA-256 digest of
that path converted to lowercase and encoded as UTF-8. Hashing made comparison
convenient; it did not make the underlying path more stable.

Display number, adapter LUID, target/source ID, friendly name, layout, resolution
and orientation did not participate in the ID. Raw paths and current geometry
were logged separately. Missing paths and duplicate candidate IDs were marked
unusable. Serial-number matching and DPI-scale validation were not tested.

Sources: [target metadata](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_target_device_name)
and [active display queries](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig).

## Observations

The initial native snapshot read three active displays: two AW2726DM monitors
with distinct paths/candidate IDs and one 55R635 display.

The owner then reported that monitors left on retained **SAME ID**, and monitors
switched off and back on reported **RETURNED WITH SAME ID**. This supports
candidate-ID stability for the power-cycle cases tested on the owner's setup.
It is owner-observed evidence; the resulting log has not been independently
analyzed. The ignored local evidence file `.quality-output/monitor-identity.jsonl`
is retained separately from the removed sample code.

Before removal, four deterministic checks passed for path-case normalization,
distinct same-model instances, missing paths, and duplicate-ID rejection.
`npm.cmd --prefix app run verify` also passed on December 4, 2026 with the sample
present: 130 frontend/tooling tests, 171 Rust tests passed with eight manual/native
tests ignored, and 37 Python checks including those four disposable checks.

## Remaining validation

The owner subsequently confirmed restart playback on December 5, 2026, along
with layout changes, required/unused mode settings and other runtime checks in
the playback validation plan. This is playback evidence rather than a repeat of
the raw-ID diagnostic. Cable/port/dock stability remains unverified.
Windows does not guarantee that the monitor device path is an immutable physical
hardware ID across all ports, docks, driver changes or reinstalls. The experiment
supports the tested power-cycle cases without establishing those broader claims.
