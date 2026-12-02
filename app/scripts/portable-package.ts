import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  writeFileSync,
} from 'node:fs';
import { join } from 'node:path';
import {
  cleanPackageDirectory,
  publishArtifactSet,
} from './portable-publication.ts';

export const PORTABLE_TARGET = 'x86_64-pc-windows-msvc';
export const PORTABLE_FOLDER = 'MacroLoom';
export const PORTABLE_EXECUTABLE = 'MacroLoom.exe';
export const PORTABLE_GUIDE = 'README.txt';
export const PORTABLE_FILES = [PORTABLE_EXECUTABLE, PORTABLE_GUIDE] as const;
export const PORTABLE_OUTPUT = 'dist/portable';
export const PORTABLE_GUIDE_SOURCE = 'docs/portable-windows.md';
export const BUILD_EXECUTABLE = 'macroloom.exe';
export const HASH_ALGORITHM = 'sha256';
export const TEXT_ENCODING = 'utf8';
export const JSON_INDENT = 2;
export const VERSION_PATTERN = /^\d+\.\d+\.\d+(?:-[\w.-]+)?$/;
export const PE = {
  dosSignature: 'MZ',
  dosHeaderSize: 64,
  headerPointer: 60,
  signature: 'PE\0\0',
  machineOffset: 4,
  machineSize: 2,
  x64: 0x8664,
} as const;
const STAGING_PREFIX = '.package-';
const ARCHIVE_SCRIPT =
  "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::CreateFromDirectory($env:MACROLOOM_STAGE, $env:MACROLOOM_ARCHIVE, [IO.Compression.CompressionLevel]::Optimal, $true)";

export type PortableSource = {
  commit: string;
  dirty: boolean;
};
export type PortableInputs = {
  version: string;
  executable: string;
  guide: string;
  source: PortableSource;
};
export type PortableArtifact = {
  archive: string;
  checksum: string;
  manifest: string;
};
export type ArchiveWriter = (folder: string, archive: string) => void;

/** @param value Parsed JSON value. @returns Its object fields, rejecting invalid configuration shapes. */
export function configurationObject(value: unknown): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value))
    throw new Error('Expected a configuration object.');
  return value as Record<string, unknown>;
}

/** @param value Configured resources or sidecars. @returns Whether no additional package files are declared. */
function emptyFiles(value: unknown): boolean {
  return value === undefined || (Array.isArray(value) && value.length === 0);
}

/** @param config Parsed Tauri configuration. @returns Nothing; rejects resources absent from the audited package allowlist. */
export function requireAuditedResources(config: Record<string, unknown>): void {
  if (config.bundle === undefined) return;
  const bundle = configurationObject(config.bundle);
  if (!emptyFiles(bundle.resources) || !emptyFiles(bundle.externalBin))
    throw new Error(
      'Update the portable file allowlist and clean-machine evidence before adding Tauri resources or sidecars.',
    );
}

/** @param executable Built executable bytes. @returns Nothing; rejects truncated, non-PE, and non-x64 build outputs. */
export function requireWindowsX64(executable: Buffer): void {
  if (
    executable.length < PE.dosHeaderSize ||
    executable.toString(TEXT_ENCODING, 0, PE.dosSignature.length) !==
      PE.dosSignature
  )
    throw new Error('Portable executable is not a Windows PE image.');
  const header = executable.readUInt32LE(PE.headerPointer);
  const machine = header + PE.machineOffset;
  if (
    header < PE.dosHeaderSize ||
    machine + PE.machineSize > executable.length ||
    executable.toString(TEXT_ENCODING, header, machine) !== PE.signature ||
    executable.readUInt16LE(machine) !== PE.x64
  )
    throw new Error('Portable executable must target Windows x64.');
}

/** @param bytes File contents. @returns The lowercase SHA-256 digest used by package checksums and inventories. */
export function sha256(bytes: Buffer): string {
  return createHash(HASH_ALGORITHM).update(bytes).digest('hex');
}

/** @param folder Fresh, allowlisted staging directory. @param archive New ZIP path. @returns Nothing; throws on Windows archive failures. */
export function createPortableArchive(folder: string, archive: string): void {
  const result = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', ARCHIVE_SCRIPT],
    {
      encoding: TEXT_ENCODING,
      windowsHide: true,
      env: {
        ...process.env,
        MACROLOOM_STAGE: folder,
        MACROLOOM_ARCHIVE: archive,
      },
    },
  );
  if (result.error) throw result.error;
  if (result.status !== 0)
    throw new Error(`Portable ZIP creation failed: ${result.stderr}`);
}

/** @param inputs Explicit build inputs. @param folder New staging folder. @returns Checksummed file inventory; copies no directory trees. */
function stageFiles(inputs: PortableInputs, folder: string) {
  const files = [
    [inputs.executable, PORTABLE_EXECUTABLE],
    [inputs.guide, PORTABLE_GUIDE],
  ];
  mkdirSync(folder);
  return files.map(
    /** @param entry Source and destination file names. @returns A staged-file checksum and size for review. */
    ([source, name]) => {
      const destination = join(folder, name);
      copyFileSync(source, destination);
      const bytes = readFileSync(destination);
      return {
        path: `${PORTABLE_FOLDER}/${name}`,
        sha256: sha256(bytes),
        bytes: bytes.length,
      };
    },
  );
}

/** @param inputs Built executable, guide, version, and source identity. @param output Artifact directory. @param archiveWriter ZIP implementation. @returns Published review paths; detected publication failures roll back the prior set, with recovery copies retained if restoration also fails. */
export function writePortablePackage(
  inputs: PortableInputs,
  output: string,
  archiveWriter: ArchiveWriter = createPortableArchive,
): PortableArtifact {
  if (!VERSION_PATTERN.test(inputs.version))
    throw new Error('Invalid portable package version.');
  requireWindowsX64(readFileSync(inputs.executable));
  mkdirSync(output, { recursive: true });
  const temporary = mkdtempSync(join(output, STAGING_PREFIX));
  try {
    return assemblePackage(inputs, output, temporary, archiveWriter);
  } finally {
    // This exact directory was created by mkdtemp above, beneath the artifact directory.
    cleanPackageDirectory(temporary);
  }
}

/** @param inputs Validated inputs. @param output Artifact directory. @param temporary Owned temporary directory. @param archiveWriter ZIP implementation. @returns Artifact paths after all content has been prepared successfully. */
function assemblePackage(
  inputs: PortableInputs,
  output: string,
  temporary: string,
  archiveWriter: ArchiveWriter,
): PortableArtifact {
  const name = `MacroLoom-${inputs.version}-windows-x64.zip`;
  const folder = join(temporary, PORTABLE_FOLDER);
  const files = stageFiles(inputs, folder);
  const archive = join(temporary, name);
  archiveWriter(folder, archive);
  const bytes = readFileSync(archive);
  const digest = sha256(bytes);
  const checksum = `${archive}.sha256`;
  const manifest = `${archive}.json`;
  writeFileSync(checksum, `${digest} *${name}\n`, TEXT_ENCODING);
  writeFileSync(
    manifest,
    `${JSON.stringify(
      {
        version: inputs.version,
        target: PORTABLE_TARGET,
        sourceCommit: inputs.source.commit,
        sourceDirty: inputs.source.dirty,
        createdAt: new Date().toISOString(),
        signed: false,
        acceptance: 'pending-clean-machine-validation',
        artifact: { name, sha256: digest, bytes: bytes.length },
        files,
      },
      null,
      JSON_INDENT,
    )}\n`,
    TEXT_ENCODING,
  );
  const destinations = {
    archive: join(output, name),
    checksum: join(output, `${name}.sha256`),
    manifest: join(output, `${name}.json`),
  };
  publishArtifactSet(
    [
      { source: archive, destination: destinations.archive },
      { source: checksum, destination: destinations.checksum },
      { source: manifest, destination: destinations.manifest },
    ],
    output,
  );
  return destinations;
}
