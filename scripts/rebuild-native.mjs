/**
 * Postinstall: rebuild native modules to match Electron's architecture.
 *
 * On Apple Silicon Macs with Rosetta, Node may run as x86_64 while Electron
 * is arm64 — causing dlopen ERR_DLOPEN_FAILED. This script detects the
 * mismatch and rebuilds native modules for the correct arch.
 *
 * CI (Linux/Windows) and matching-arch environments are left untouched.
 */
import { execSync } from 'child_process'
import { existsSync } from 'fs'
import { join, dirname } from 'path'
import { createRequire } from 'module'
import { fileURLToPath } from 'url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)

if (process.platform !== 'darwin') process.exit(0)

// Find Electron binary
const electronPkg = require.resolve('electron/package.json')
const electronBin = join(dirname(electronPkg), 'dist', 'Electron.app', 'Contents', 'MacOS', 'Electron')

if (!existsSync(electronBin)) process.exit(0)

let electronArch
try {
  const out = execSync(`file "${electronBin}"`, { encoding: 'utf8' })
  electronArch = out.includes('arm64') ? 'arm64' : 'x86_64'
} catch {
  process.exit(0)
}

const nodeArch = process.arch

const norm = (a) => (a === 'x86_64' ? 'x64' : a)
const eArch = norm(electronArch)
const nArch = norm(nodeArch)

if (eArch !== nArch) {
  console.log(`[rebuild-native] Arch mismatch: Node=${nArch}, Electron=${eArch} — rebuilding...`)
  execSync(`npx electron-rebuild -a ${eArch}`, { stdio: 'inherit' })
  console.log('[rebuild-native] Done.')
} else {
  console.log(`[rebuild-native] Arch matches (${eArch}), skip rebuild.`)
}
