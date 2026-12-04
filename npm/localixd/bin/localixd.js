#!/usr/bin/env node
// The `localixd` command of the npm package `localixd` (site/content/docs/running.md, "Install"). It finds
// this system's executable in the platform package `@localix-ai/localixd-<os>-<arch>`, an
// optional dependency npm installs only where its `os` and `cpu` match, and runs it with this
// process's arguments and stdio. It ends as the executable ends: with its exit code, or by the
// signal that stopped it. The executable is the release's own signed file; this script only finds
// and starts it, and downloads nothing.
'use strict'

const { spawn } = require('node:child_process')
const path = require('node:path')

// The systems a release builds, as Node names them (process.platform, process.arch).
const BUILT = ['darwin-arm64', 'darwin-x64', 'linux-arm64', 'linux-x64']
// Signals sent to this process alone (kill <pid>, a supervisor) are passed on, so the daemon
// stops as it would on its own. One from the terminal reaches both, and localixd takes a second
// one as the first.
const PASSED = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT']

function fail(message) {
  process.stderr.write(`localixd: ${message}\n`)
  process.exit(1)
}

// Android runs the Linux executable: it is static, so it needs nothing of the system's own C
// library. Node names Android `android` (Termux's node, also when a distribution under proot
// runs it), and the Linux packages list it in `os` so npm installs them there.
const platform = process.platform === 'android' ? 'linux' : process.platform
const system = `${platform}-${process.arch}`
if (!BUILT.includes(system)) {
  const named = `${process.platform}-${process.arch}`
  fail(`${named} is not supported: macOS, Linux and Android on arm64 or x64 are`)
}

const name = `@localix-ai/localixd-${system}`
let executable
try {
  executable = path.join(path.dirname(require.resolve(`${name}/package.json`)), 'bin', 'localixd')
} catch {
  fail(
    `${name} is not installed. npm installs it with localixd unless optional dependencies ` +
      'are left out (--omit=optional, --no-optional): install localixd again without that flag',
  )
}

const child = spawn(executable, process.argv.slice(2), { stdio: 'inherit' })
for (const signal of PASSED) process.on(signal, () => child.kill(signal))

child.on('error', (error) => fail(`could not start ${executable}: ${error.message}`))
child.on('exit', (code, signal) => {
  if (signal) {
    // The default action again, so this process ends by the same signal for whoever waits on it.
    for (const passed of PASSED) process.removeAllListeners(passed)
    process.kill(process.pid, signal)
    return
  }
  process.exit(code ?? 1)
})
