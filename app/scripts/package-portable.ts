import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BUILD_EXECUTABLE,
  PORTABLE_GUIDE_SOURCE,
  PORTABLE_OUTPUT,
  PORTABLE_TARGET,
  TEXT_ENCODING,
  VERSION_PATTERN,
  configurationObject,
  requireAuditedResources,
  writePortablePackage,
  type PortableSource,
} from './portable-package.ts';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const APP = join(ROOT, 'app');
const CRATE = join(APP, 'src-tauri');
const TARGET_DIRECTORY = join(CRATE, 'target');
const CARGO_VERSION = /^version\s*=\s*"([^"]+)"\s*$/m;
const PACKAGE_SECTION = 'package]';
const BUILD_ARGUMENTS = [
  join(APP, 'node_modules/@tauri-apps/cli/tauri.js'),
  'build',
  '--no-bundle',
  '--target',
  PORTABLE_TARGET,
  '--',
  '--locked',
  '--offline',
];

/** @param path JSON configuration path. @returns Parsed fields, rejecting invalid file data. */
function readConfiguration(path: string): Record<string, unknown> {
  const value: unknown = JSON.parse(readFileSync(path, TEXT_ENCODING));
  return configurationObject(value);
}

/** @param manifest Parsed frontend or Tauri manifest. @returns A filename-safe semantic version, rejecting missing or invalid versions. */
function manifestVersion(manifest: Record<string, unknown>): string {
  const version = manifest.version;
  if (typeof version !== 'string' || !VERSION_PATTERN.test(version))
    throw new Error('Missing or invalid application version.');
  return version;
}

/** @param root Repository root. @returns The coordinated application version; rejects manifest drift and unaudited external resources. */
export function portableVersion(root: string): string {
  const frontend = readConfiguration(join(root, 'app/package.json'));
  const tauri = readConfiguration(join(root, 'app/src-tauri/tauri.conf.json'));
  requireAuditedResources(tauri);
  const windows = configurationObject(configurationObject(tauri.build).windows);
  if (windows.staticVCRuntime !== true)
    throw new Error(
      'Portable builds require build.windows.staticVCRuntime=true.',
    );
  const cargo = readFileSync(
    join(root, 'app/src-tauri/Cargo.toml'),
    TEXT_ENCODING,
  );
  const section = cargo.split(/^\[/m).find(
    /** @param entry A TOML section. @returns Whether it contains package metadata. */
    (entry) => entry.startsWith(PACKAGE_SECTION),
  );
  const version = manifestVersion(frontend);
  if (
    version !== manifestVersion(tauri) ||
    section?.match(CARGO_VERSION)?.[1] !== version
  )
    throw new Error('Frontend, Tauri, and Cargo package versions must agree.');
  return version;
}

/** @param root Repository root. @param args Git arguments. @returns Trimmed Git output; propagates tool or command failures. */
function gitOutput(root: string, args: string[]): string {
  const result = spawnSync('git', args, { cwd: root, encoding: TEXT_ENCODING });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Git failed: ${result.stderr}`);
  return result.stdout.trim();
}

/** @param root Repository root. @returns The source commit and whether the build includes index, worktree, or untracked changes. */
function sourceIdentity(root: string): PortableSource {
  return {
    commit: gitOutput(root, ['rev-parse', 'HEAD']),
    dirty:
      gitOutput(root, ['status', '--porcelain=v1', '--untracked-files=all']) !==
      '',
  };
}

/** @returns Nothing; builds the locked Windows x64 release with embedded frontend and static MSVC runtime, failing before packaging on any build error. */
function buildPortableExecutable(): void {
  const result = spawnSync(process.execPath, BUILD_ARGUMENTS, {
    cwd: APP,
    stdio: 'inherit',
    shell: false,
    env: {
      ...process.env,
      CARGO_TARGET_DIR: TARGET_DIRECTORY,
      // The checked-in build.windows.staticVCRuntime setting owns this choice.
      STATIC_VCRUNTIME: undefined,
    },
  });
  if (result.error) throw result.error;
  if (result.status !== 0)
    throw new Error(
      'Windows release build failed; no new portable package was produced.',
    );
}

/** @returns Nothing; creates an unsigned review ZIP, checksum, and provenance manifest on Windows, without publishing or claiming clean-machine acceptance. */
function main(): void {
  if (process.platform !== 'win32')
    throw new Error(
      'Build the portable ZIP on Windows with the pinned development prerequisites.',
    );
  if (process.argv.length !== 2)
    throw new Error('Usage: npm --prefix app run package:portable');
  const version = portableVersion(ROOT);
  const source = sourceIdentity(ROOT);
  buildPortableExecutable();
  const artifact = writePortablePackage(
    {
      version,
      source,
      executable: join(
        TARGET_DIRECTORY,
        PORTABLE_TARGET,
        'release',
        BUILD_EXECUTABLE,
      ),
      guide: join(ROOT, PORTABLE_GUIDE_SOURCE),
    },
    join(ROOT, PORTABLE_OUTPUT),
  );
  console.log(
    `Review ZIP: ${artifact.archive}\nChecksum: ${artifact.checksum}\nBuild manifest: ${artifact.manifest}`,
  );
  console.log(
    'Clean-machine acceptance is pending. Do not publish this review build before acceptance.',
  );
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  try {
    main();
  } catch (error) {
    console.error(String(error));
    process.exitCode = 1;
  }
}
