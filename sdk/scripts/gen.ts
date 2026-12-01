/**
 * Writes `src/generated/` from the daemon's two schemas (D3, LS-TYPE-1: the wire's types come from
 * its contract, never typed by hand): ACP v2 as the daemon pins it
 * (`crates/contracts/schema/acp-sdk/schema.unstable.json`) with the `_ai.localix/*` extension over
 * it (`crates/contracts/tests/fixtures/ai.localix.schema.json`), read by flowapi's `rpc` into the
 * types, each side's method tables, the `_meta` keys and carriers, the error codes, the decoders
 * and the peer. The SDK is a client: the module is written for the `client` side alone (`as`), so
 * its decoders are those of what a client receives and its peer is the client's. It also holds
 * `package.json`'s version to the daemon's (`Cargo.toml`).
 *
 *   bun scripts/gen.ts           writes the files
 *   bun scripts/gen.ts --check   fails when a file differs from what it would write
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'

import { formatDiagnostic, rpc } from '@localix-ai/flowapi'
import { readProtocol } from '@localix-ai/flowapi/node'

const SDK = join(import.meta.dir, '..')
const ROOT = join(SDK, '..')
const OUT = join(SDK, 'src/generated')
// Relative to the repository's root: the paths are the documents' URIs, so they stay the same on
// every machine.
const BASE = 'crates/contracts/schema/acp-sdk/schema.unstable.json'
const EXTENSION = 'crates/contracts/tests/fixtures/ai.localix.schema.json'
// The side the SDK speaks for.
const SIDE = 'client'

const check = process.argv.includes('--check')

/** Every file under `dir`, relative to it. */
function listed(dir: string): string[] {
  if (!existsSync(dir)) return []
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(dir, join(entry.parentPath, entry.name)))
}

/** The workspace's version in `Cargo.toml` (`[workspace.package]`). */
function daemonVersion(): string {
  const cargo = readFileSync(join(ROOT, 'Cargo.toml'), 'utf8')
  const section = cargo.split('[workspace.package]')[1] ?? ''
  const version = /^version = "([^"]+)"/m.exec(section)?.[1]
  if (version === undefined) throw new Error('Cargo.toml names no [workspace.package] version')
  return version
}

process.chdir(ROOT)
const read = await readProtocol(BASE, [EXTENSION])
const { diagnostics: findings, files } = await rpc(read.documents, read.layers, { as: SIDE })
for (const d of findings) console.error(formatDiagnostic(d))
if (files.length === 0 || findings.some((d) => d.severity === 'error')) {
  console.error('gen: flowapi wrote no protocol; see its findings above')
  process.exit(1)
}

const differ: string[] = []
const written = new Set(files.map((f) => f.path))
for (const file of files) {
  const path = join(OUT, file.path)
  const now = existsSync(path) ? readFileSync(path, 'utf8') : null
  if (now === file.text) continue
  differ.push(file.path)
  if (check) continue
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, file.text)
}
for (const stale of listed(OUT).filter((path) => !written.has(path))) {
  differ.push(`${stale} (no longer written)`)
  if (!check) rmSync(join(OUT, stale))
}

const manifestPath = join(SDK, 'package.json')
const manifest = JSON.parse(readFileSync(manifestPath, 'utf8')) as { version?: string }
const version = daemonVersion()
if (manifest.version !== version) {
  differ.push(`package.json version ${manifest.version} (the daemon's is ${version})`)
  if (!check) {
    const text = readFileSync(manifestPath, 'utf8')
    writeFileSync(manifestPath, text.replace(/"version": "[^"]*"/, `"version": "${version}"`))
  }
}

if (check && differ.length > 0) {
  console.error(
    `gen: these differ from the schemas; run \`bun run gen\`:\n  ${differ.join('\n  ')}`,
  )
  process.exit(1)
}
console.log(check ? 'gen: up to date' : `gen: ${differ.length} file(s) written`)
