import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test, type TestContext } from 'node:test';
import { portableVersion } from './package-portable.ts';
import {
  BUILD_EXECUTABLE,
  PE,
  PORTABLE_EXECUTABLE,
  PORTABLE_FILES,
  PORTABLE_FOLDER,
  PORTABLE_GUIDE,
  PORTABLE_TARGET,
  TEXT_ENCODING,
  configurationObject,
  requireAuditedResources,
  requireWindowsX64,
  sha256,
  writePortablePackage,
  type PortableInputs,
} from './portable-package.ts';

const VERSION = '0.1.0';
const OTHER_VERSION = '0.2.0';
const SOURCE_COMMIT = '7c0cf0600000000000000000000000000000000000';
const GUIDE_CONTENT = 'Portable guide fixture';
const PERSONAL_RECORDING = '{"name":"Private recording"}';
const PERSONAL_FILE = 'macros/private.json';
const ARCHIVE_CONTENT = Buffer.from('Fixture archive output');
const REPLACEMENT_ARCHIVE = Buffer.from('Different replacement archive output');
const PREVIOUS_ARCHIVE = 'Previous accepted archive';
const ARCHIVE_FAILURE = 'Fixture archive failure';
const TEMPORARY_PREFIX = 'macroloom portable [$] ';
const FIXTURE_BUFFER_SIZE =
  PE.dosHeaderSize + PE.machineOffset + PE.machineSize;
const X86_MACHINE = 0x014c;
const INVALID_VERSION = '../../escape';
const EXTRA_RESOURCE = 'extra-resource';
const APP_MANIFEST = 'app/package.json';
const TAURI_MANIFEST = 'app/src-tauri/tauri.conf.json';
const CARGO_MANIFEST = 'app/src-tauri/Cargo.toml';
const EXPAND_SCRIPT =
  "$ErrorActionPreference = 'Stop'; Expand-Archive -LiteralPath $env:MACROLOOM_ARCHIVE -DestinationPath $env:MACROLOOM_EXTRACT";
const LOCK_TIMEOUT_MS = 10_000;
const LOCKED_SIDECARS = ['checksum', 'manifest'] as const;
const LOCK_SCRIPT =
  "$ErrorActionPreference = 'Stop'; $stream = [IO.File]::Open($env:MACROLOOM_LOCKED_FILE, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read); try { [Console]::Out.WriteLine('locked'); [Console]::Out.Flush(); [Console]::In.ReadLine() | Out-Null } finally { $stream.Dispose() }";

/** @param file Existing sidecar path. @returns A disposer after a real Windows handle permits reads but denies replacement; callers await disposal before deleting their fixture. */
async function lockSidecar(file: string): Promise<() => Promise<void>> {
  const child = spawn(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', LOCK_SCRIPT],
    {
      stdio: 'pipe',
      windowsHide: true,
      env: { ...process.env, MACROLOOM_LOCKED_FILE: file },
    },
  );
  const closed = once(child, 'close');
  try {
    await Promise.race([
      once(child.stdout, 'data', {
        signal: AbortSignal.timeout(LOCK_TIMEOUT_MS),
      }),
      closed.then(
        /** @returns Never; a lock-holder exit before readiness invalidates the regression setup. */
        () => {
          throw new Error(
            'Sidecar lock process exited before acquiring its handle.',
          );
        },
      ),
    ]);
  } catch (error) {
    child.kill();
    await closed;
    throw error;
  }
  /** @returns Completion after the fixture releases its file handle and process pipes. */
  return async () => {
    child.stdin.end();
    await closed;
  };
}

/** @param machine PE architecture. @returns Minimal bytes sufficient to verify the executable architecture guard. */
function executableFixture(machine: number = PE.x64): Buffer {
  const bytes = Buffer.alloc(FIXTURE_BUFFER_SIZE);
  bytes.write(PE.dosSignature);
  bytes.writeUInt32LE(PE.dosHeaderSize, PE.headerPointer);
  bytes.write(PE.signature, PE.dosHeaderSize);
  bytes.writeUInt16LE(machine, PE.dosHeaderSize + PE.machineOffset);
  return bytes;
}

/** @param path Fixture path. @param content File data. @returns Nothing; creates only required parent directories and writes the fixture. */
function fixtureFile(path: string, content: string | Buffer): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

/** @param context Test cleanup owner. @returns Isolated package inputs, root, and output beside a deliberately private recording. */
function fixture(context: TestContext) {
  const root = mkdtempSync(join(tmpdir(), TEMPORARY_PREFIX));
  context.after(
    /** @returns Nothing; removes only this test's exact mkdtemp-owned directory. */
    () => rmSync(root, { recursive: true, force: true }),
  );
  const executable = join(root, 'build', BUILD_EXECUTABLE);
  const guide = join(root, 'guide.md');
  fixtureFile(executable, executableFixture());
  fixtureFile(guide, GUIDE_CONTENT);
  fixtureFile(join(dirname(executable), PERSONAL_FILE), PERSONAL_RECORDING);
  fixtureFile(`${executable}.pdb`, GUIDE_CONTENT);
  const inputs: PortableInputs = {
    version: VERSION,
    executable,
    guide,
    source: { commit: SOURCE_COMMIT, dirty: true },
  };
  return { root, inputs, output: join(root, 'artifacts') };
}

/** @param folder Allowlisted staging directory. @param archive Output fixture archive. @returns Nothing; inspects actual staged files before simulating compression. */
function inspectStaging(folder: string, archive: string): void {
  assert.deepEqual(readdirSync(folder).sort(), [...PORTABLE_FILES].sort());
  assert.equal(
    readFileSync(join(folder, PORTABLE_GUIDE), TEXT_ENCODING),
    GUIDE_CONTENT,
  );
  writeFileSync(archive, ARCHIVE_CONTENT);
}

/** The packager copies only approved files, records dirty provenance honestly, and never touches adjacent personal macros. */
void test('portable staging excludes recordings and symbols and records matching checksums', (context) => {
  const { inputs, output } = fixture(context);
  const artifact = writePortablePackage(inputs, output, inspectStaging);
  assert.deepEqual(
    readdirSync(output).sort(),
    [artifact.archive, artifact.manifest, artifact.checksum]
      .map(
        /** @param path Published artifact path. @returns Its file name for the directory comparison. */
        (path) => path.slice(output.length + 1),
      )
      .sort(),
  );
  assert.equal(
    readFileSync(
      join(dirname(inputs.executable), PERSONAL_FILE),
      TEXT_ENCODING,
    ),
    PERSONAL_RECORDING,
  );
  assert.equal(
    readFileSync(artifact.checksum, TEXT_ENCODING),
    `${sha256(ARCHIVE_CONTENT)} *MacroLoom-${VERSION}-windows-x64.zip\n`,
  );
  const parsed: unknown = JSON.parse(
    readFileSync(artifact.manifest, TEXT_ENCODING),
  );
  const manifest = configurationObject(parsed);
  assert.equal(manifest.sourceCommit, SOURCE_COMMIT);
  assert.equal(manifest.sourceDirty, inputs.source.dirty);
  assert.equal(manifest.target, PORTABLE_TARGET);
  assert.equal(manifest.signed, false);
  assert.equal(manifest.acceptance, 'pending-clean-machine-validation');
  assert.deepEqual(manifest.artifact, {
    name: `MacroLoom-${VERSION}-windows-x64.zip`,
    sha256: sha256(ARCHIVE_CONTENT),
    bytes: ARCHIVE_CONTENT.length,
  });
});

/** A compression failure preserves the previous review outputs and removes partial staging without touching recordings. */
void test('failed packaging retains prior artifacts and cleans temporary files', (context) => {
  const { inputs, output } = fixture(context);
  const artifact = writePortablePackage(inputs, output, inspectStaging);
  writeFileSync(artifact.archive, PREVIOUS_ARCHIVE);
  const previousChecksum = readFileSync(artifact.checksum);
  assert.throws(
    /** @returns Nothing; simulates an archiver that leaves a partial ZIP and then fails. */
    () =>
      writePortablePackage(
        inputs,
        output,
        /** @param _folder Staging directory. @param archive Partial ZIP path. @returns Never; fails after writing output. */
        (_folder, archive) => {
          writeFileSync(archive, ARCHIVE_CONTENT);
          throw new Error(ARCHIVE_FAILURE);
        },
      ),
    { message: ARCHIVE_FAILURE },
  );
  assert.equal(readFileSync(artifact.archive, TEXT_ENCODING), PREVIOUS_ARCHIVE);
  assert.deepEqual(readFileSync(artifact.checksum), previousChecksum);
  assert.equal(readdirSync(output).length, Object.keys(artifact).length);
});

for (const sidecar of LOCKED_SIDECARS) {
  /** Publication failures must restore the entire previous artifact set, including files replaced before the locked sidecar is reached. */
  void test(
    `Windows locked ${sidecar} preserves the complete previous artifact set`,
    { skip: process.platform !== 'win32', timeout: LOCK_TIMEOUT_MS },
    async (context) => {
      const { inputs, output } = fixture(context);
      const artifact = writePortablePackage(inputs, output, inspectStaging);
      const paths = Object.values(artifact);
      const previous = paths.map(
        /** @param path Published file path. @returns Its previous bytes for the all-or-nothing assertion. */
        (path) => readFileSync(path),
      );
      const release = await lockSidecar(artifact[sidecar]);
      try {
        assert.throws(
          /** @returns Nothing; attempts to publish different ZIP bytes while a previous sidecar denies replacement. */
          () =>
            writePortablePackage(
              inputs,
              output,
              /** @param _folder Fresh staging directory. @param archive New archive path. @returns Nothing; writes a distinguishable replacement. */
              (_folder, archive) => {
                writeFileSync(archive, REPLACEMENT_ARCHIVE);
              },
            ),
          /EPERM|EACCES/,
        );
        assert.deepEqual(
          paths.map(
            /** @param path Published file path. @returns Actual post-failure bytes. */
            (path) => readFileSync(path),
          ),
          previous,
        );
        assert.equal(readdirSync(output).length, paths.length);
      } finally {
        await release();
      }
    },
  );
}

/** Invalid filenames and foreign executable targets cannot escape the artifact directory or produce a misleading x64 ZIP. */
void test('portable inputs reject unsafe versions and invalid executable architectures', (context) => {
  const { inputs, output } = fixture(context);
  assert.throws(
    /** @returns Nothing; attempts a path-traversing release version. */
    () =>
      writePortablePackage(
        { ...inputs, version: INVALID_VERSION },
        output,
        inspectStaging,
      ),
    /version/,
  );
  assert.throws(
    /** @returns Nothing; verifies a 32-bit executable cannot be advertised as x64. */
    () => requireWindowsX64(executableFixture(X86_MACHINE)),
    /x64/,
  );
  assert.throws(
    /** @returns Nothing; rejects a truncated executable header. */
    () => requireWindowsX64(Buffer.alloc(PE.headerPointer)),
    /PE image/,
  );
  const corrupt = executableFixture();
  corrupt.writeUInt32LE(FIXTURE_BUFFER_SIZE, PE.headerPointer);
  assert.throws(
    /** @returns Nothing; rejects a PE pointer outside the file. */
    () => requireWindowsX64(corrupt),
    /x64/,
  );
});

/** Manifest drift and unlisted Tauri sidecars/resources fail before a package can omit newly required application files. */
void test('portable build validates coordinated versions and the resource boundary', (context) => {
  const { root } = fixture(context);
  fixtureFile(join(root, APP_MANIFEST), JSON.stringify({ version: VERSION }));
  fixtureFile(
    join(root, TAURI_MANIFEST),
    JSON.stringify({
      version: VERSION,
      build: { windows: { staticVCRuntime: true } },
      bundle: { active: false },
    }),
  );
  fixtureFile(
    join(root, CARGO_MANIFEST),
    `[package]\nname = "fixture"\nversion = "${VERSION}"\n\n[dependencies]\nother = "${OTHER_VERSION}"\n`,
  );
  assert.equal(portableVersion(root), VERSION);
  fixtureFile(
    join(root, APP_MANIFEST),
    JSON.stringify({ version: OTHER_VERSION }),
  );
  assert.throws(
    /** @returns Nothing; detects frontend/native version disagreement. */
    () => portableVersion(root),
    /versions must agree/,
  );
  fixtureFile(
    join(root, TAURI_MANIFEST),
    JSON.stringify({
      version: VERSION,
      build: { windows: { staticVCRuntime: false } },
    }),
  );
  assert.throws(
    /** @returns Nothing; prevents silently adding an undocumented Visual C++ runtime prerequisite. */
    () => portableVersion(root),
    /staticVCRuntime/,
  );
  for (const field of ['resources', 'externalBin']) {
    assert.throws(
      /** @returns Nothing; rejects each form of unlisted runtime files. */
      () => requireAuditedResources({ bundle: { [field]: [EXTRA_RESOURCE] } }),
      /allowlist/,
    );
  }
});

/** Real Windows ZIP creation/extraction proves nested staging is clean and preserves file bytes even when paths contain spaces and wildcard characters. */
void test(
  'Windows portable ZIP round trip contains only executable and guide',
  { skip: process.platform !== 'win32' },
  (context) => {
    const { root, inputs, output } = fixture(context);
    const artifact = writePortablePackage(inputs, output);
    const extraction = join(root, 'extracted');
    const result = spawnSync(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-Command', EXPAND_SCRIPT],
      {
        encoding: TEXT_ENCODING,
        windowsHide: true,
        env: {
          ...process.env,
          MACROLOOM_ARCHIVE: artifact.archive,
          MACROLOOM_EXTRACT: extraction,
        },
      },
    );
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(readdirSync(extraction), [PORTABLE_FOLDER]);
    const extracted = join(extraction, PORTABLE_FOLDER);
    assert.deepEqual(readdirSync(extracted).sort(), [...PORTABLE_FILES].sort());
    assert.deepEqual(
      readFileSync(join(extracted, PORTABLE_EXECUTABLE)),
      readFileSync(inputs.executable),
    );
    assert.equal(
      readFileSync(join(extracted, PORTABLE_GUIDE), TEXT_ENCODING),
      GUIDE_CONTENT,
    );
  },
);
