/**
 * Tauri v2 API adapter layer
 *
 * Replaces Electron's window.api (preload IPC) with Tauri's invoke pattern.
 * Every method wraps `invoke('command_name', { args })` in a try/catch that
 * returns `IpcResult<T>` — the same shape the Electron IPC handlers produce.
 *
 * Usage:
 *   import { api } from '@/lib/api-adapter'
 *   const result = await api.invoices.getAll()
 *   // result: IpcResult<Invoice[] | PaginatedResult<Invoice>>
 */

import { invoke } from '@tauri-apps/api/core'
import { check as checkForUpdate, type DownloadEvent, type Update } from '@tauri-apps/plugin-updater'
import { relaunch } from '@tauri-apps/plugin-process'
import type {
  IpcResult,
  Invoice,
  InvoiceFilters,
  CreateInvoiceParams,
  UpdateInvoiceParams,
  EmailAccount,
  CreateEmailAccountParams,
  UpdateEmailAccountParams,
  Reimbursement,
  CreateReimbursementParams,
  UpdateReimbursementParams,
  ReimbursementFilters,
  MatchingResult,
  ParsePreview,
  ImportSummary,
  EmailSyncResult,
  SyncLog,
  SentEmail,
  PaginatedResult,
  OperationLog
} from '../../../shared/types'

// ---------------------------------------------------------------------------
// Helper: wrap Tauri invoke to produce IpcResult<T>
// ---------------------------------------------------------------------------

async function invokeAsResult<T>(cmd: string, args?: Record<string, unknown>): Promise<IpcResult<T>> {
  try {
    const data = await invoke<T>(cmd, args ?? {})
    return { success: true, data }
  } catch (err: unknown) {
    const message = err instanceof Error ? err.message : String(err)
    return { success: false, error: message }
  }
}

// ---------------------------------------------------------------------------
// Updater
//
// The About dialog keeps the interface of the Electron updater — status events,
// progress events and the actions check / download / install. Only the
// transport differs: the Tauri updater plugin does the work.
// ---------------------------------------------------------------------------

type UpdateStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'not-available'
  | 'downloading'
  | 'downloaded'
  | 'error'

type UpdateProgress = { percent: number; transferred: number; total: number }

const statusListeners = new Set<(status: UpdateStatus, info?: string) => void>()
const progressListeners = new Set<(progress: UpdateProgress) => void>()

function emitStatus(status: UpdateStatus, info?: string): void {
  statusListeners.forEach((listener) => listener(status, info))
}

function describeError(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

/** The update found by the last check, held until it is installed or replaced. */
let pendingUpdate: Update | null = null
let updateDownloaded = false

async function lookForUpdates(): Promise<void> {
  emitStatus('checking')
  try {
    const update = await checkForUpdate({ timeout: 15000 })
    if (pendingUpdate && pendingUpdate !== update) {
      await pendingUpdate.close().catch(() => undefined)
    }
    pendingUpdate = update
    updateDownloaded = false
    if (update) {
      emitStatus('available', update.version)
    } else {
      emitStatus('not-available')
    }
  } catch (err) {
    pendingUpdate = null
    emitStatus('error', describeError(err))
    throw err
  }
}

async function downloadUpdate(): Promise<void> {
  const update = pendingUpdate
  if (!update) throw new Error('请先检查更新')
  emitStatus('downloading')

  let total = 0
  let transferred = 0
  await update.download((event: DownloadEvent) => {
    if (event.event === 'Started') {
      total = event.data.contentLength ?? 0
    } else if (event.event === 'Progress') {
      transferred += event.data.chunkLength
      const progress: UpdateProgress = {
        percent: total > 0 ? Math.min(100, Math.round((transferred / total) * 100)) : 0,
        transferred,
        total
      }
      progressListeners.forEach((listener) => listener(progress))
    }
  })
  updateDownloaded = true
  emitStatus('downloaded')
}

async function installUpdate(): Promise<void> {
  const update = pendingUpdate
  if (!update || !updateDownloaded) throw new Error('更新尚未下载完成')
  // On Windows the installer restarts the app by itself; elsewhere the new
  // version starts with the relaunch below.
  await update.install()
  await relaunch()
}

// Like the Electron build, look for updates when the application starts. The
// result only shows up in the About dialog. Not in development mode: there is
// no installed application to update there.
if (import.meta.env.PROD) {
  lookForUpdates().catch(() => undefined)
}

// ---------------------------------------------------------------------------
// api object — mirrors window.api from preload/index.ts exactly
// ---------------------------------------------------------------------------

export const api = {
  // ============ Invoices ============
  invoices: {
    getAll(
      filters?: InvoiceFilters,
      pagination?: { page: number; pageSize: number }
    ): Promise<IpcResult<Invoice[] | PaginatedResult<Invoice>>> {
      return invokeAsResult('invoices_get_all', { filters, pagination })
    },

    getById(id: number): Promise<IpcResult<Invoice | null>> {
      return invokeAsResult('invoices_get_by_id', { id })
    },

    create(params: CreateInvoiceParams): Promise<IpcResult<Invoice>> {
      return invokeAsResult('invoices_create', { params })
    },

    remove(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('invoices_remove', { id })
    },

    importFiles(): Promise<IpcResult<string[]>> {
      return invokeAsResult('invoices_import_files')
    },

    importAndParse(filePaths: string[]): Promise<IpcResult<ImportSummary>> {
      return invokeAsResult('invoices_import_and_parse', { filePaths })
    },

    parseFile(filePath: string): Promise<IpcResult<ParsePreview | null>> {
      return invokeAsResult('invoices_parse_file', { filePath })
    },

    countByStatus(): Promise<IpcResult<{ status: string; count: number; totalAmount: number }[]>> {
      return invokeAsResult('invoices_count_by_status')
    },

    openFile(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('invoices_open_file', { id })
    },

    readFileAsBase64(id: number): Promise<IpcResult<string>> {
      return invokeAsResult('invoices_read_file_as_base64', { id })
    },

    /** Images embedded in an OFD invoice, as data URLs. */
    extractOfdImages(id: number): Promise<IpcResult<string[]>> {
      return invokeAsResult('invoices_extract_ofd_images', { id })
    },

    batchDelete(ids: number[]): Promise<IpcResult<void>> {
      return invokeAsResult('invoices_batch_delete', { ids })
    },

    batchUpdateCategory(ids: number[], category: string): Promise<IpcResult<void>> {
      return invokeAsResult('invoices_batch_update_category', { ids, category })
    },

    exportFiles(ids: number[]): Promise<IpcResult<string>> {
      return invokeAsResult('invoices_export_files', { ids })
    },

    update(id: number, params: UpdateInvoiceParams): Promise<IpcResult<void>> {
      return invokeAsResult('invoices_update', { id, params })
    },

    getCategories(): Promise<IpcResult<string[]>> {
      return invokeAsResult('invoices_get_categories')
    },

    batchRename(): Promise<IpcResult<string>> {
      return invokeAsResult('invoices_batch_rename')
    },

    exportCsv(filters?: InvoiceFilters): Promise<IpcResult<string>> {
      return invokeAsResult('invoices_export_csv', { filters })
    }
  },

  // ============ Email Accounts ============
  emailAccounts: {
    getAll(): Promise<IpcResult<EmailAccount[]>> {
      return invokeAsResult('email_accounts_get_all')
    },

    getById(id: number): Promise<IpcResult<EmailAccount | null>> {
      return invokeAsResult('email_accounts_get_by_id', { id })
    },

    create(params: CreateEmailAccountParams): Promise<IpcResult<EmailAccount>> {
      return invokeAsResult('email_accounts_create', { params })
    },

    update(id: number, data: UpdateEmailAccountParams): Promise<IpcResult<void>> {
      return invokeAsResult('email_accounts_update', { id, params: data })
    },

    remove(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('email_accounts_remove', { id })
    },

    testConnection(params: CreateEmailAccountParams): Promise<IpcResult<boolean>> {
      return invokeAsResult('email_accounts_test_connection', { params })
    },

    syncEmails(accountId: number): Promise<IpcResult<EmailSyncResult>> {
      return invokeAsResult('email_accounts_sync_emails', { id: accountId })
    },

    testConnectionById(accountId: number): Promise<IpcResult<boolean>> {
      return invokeAsResult('email_accounts_test_connection_by_id', { id: accountId })
    },

    listFolders(params: {
      imapHost: string
      imapPort: number
      email: string
      password: string
    }): Promise<IpcResult<string[]>> {
      return invokeAsResult('email_accounts_list_folders', {
        host: params.imapHost,
        port: params.imapPort,
        user: params.email,
        password: params.password
      })
    },

    listFoldersById(accountId: number): Promise<IpcResult<string[]>> {
      return invokeAsResult('email_accounts_list_folders_by_id', { id: accountId })
    },

    resetSync(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('email_accounts_reset_sync', { id })
    }
  },

  // ============ Email Sync ============
  emailSync: {
    getLog(): Promise<IpcResult<string>> {
      return invokeAsResult('email_sync_get_log')
    },

    clearLog(): Promise<IpcResult<void>> {
      return invokeAsResult('email_sync_clear_log')
    },

    setDebug(enabled: boolean): Promise<IpcResult<void>> {
      return invokeAsResult('email_sync_set_debug', { enabled })
    }
  },

  // ============ Sync Logs ============
  syncLogs: {
    getAll(accountId?: number): Promise<IpcResult<SyncLog[]>> {
      return invokeAsResult('sync_logs_get_all', { accountId })
    },

    getById(id: number): Promise<IpcResult<SyncLog | null>> {
      return invokeAsResult('sync_logs_get_by_id', { id })
    },

    remove(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('sync_logs_remove', { id })
    },

    clearAll(): Promise<IpcResult<void>> {
      return invokeAsResult('sync_logs_clear_all')
    },

    clearByAccount(accountId: number): Promise<IpcResult<void>> {
      return invokeAsResult('sync_logs_clear_by_account', { accountId })
    }
  },

  // ============ Reimbursements ============
  reimbursements: {
    getAll(
      filters?: ReimbursementFilters,
      pagination?: { page: number; pageSize: number }
    ): Promise<IpcResult<Reimbursement[] | PaginatedResult<Reimbursement>>> {
      return invokeAsResult('reimbursements_get_all', { filters, pagination })
    },

    getById(id: number): Promise<IpcResult<Reimbursement | null>> {
      return invokeAsResult('reimbursements_get_by_id', { id })
    },

    create(params: CreateReimbursementParams): Promise<IpcResult<Reimbursement>> {
      return invokeAsResult('reimbursements_create', { params })
    },

    update(id: number, params: UpdateReimbursementParams): Promise<IpcResult<void>> {
      return invokeAsResult('reimbursements_update', { id, params })
    },

    remove(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('reimbursements_remove', { id })
    },

    sendEmail(
      id: number,
      emailTo: string,
      options?: { customSubject?: string; customBody?: string }
    ): Promise<IpcResult<void>> {
      return invokeAsResult('reimbursements_send_email', { id, emailTo, options })
    },

    previewEmail(
      id: number,
      options?: { customSubject?: string; customBody?: string }
    ): Promise<IpcResult<{ subject: string; html: string }>> {
      return invokeAsResult('reimbursements_preview_email', { id, options })
    },

    countByStatus(): Promise<
      IpcResult<{ status: string; count: number; totalAmount: number }[]>
    > {
      return invokeAsResult('reimbursements_count_by_status')
    }
  },

  // ============ Matching ============
  matching: {
    findBestCombinations(targetAmount: number): Promise<IpcResult<MatchingResult[]>> {
      return invokeAsResult('matching_find_best_combinations', { targetAmount })
    }
  },

  // ============ Sent Emails ============
  sentEmails: {
    getAll(): Promise<IpcResult<SentEmail[]>> {
      return invokeAsResult('sent_emails_get_all')
    },

    findByReimbursement(reimbId: number): Promise<IpcResult<SentEmail[]>> {
      return invokeAsResult('sent_emails_find_by_reimbursement', { reimbursementId: reimbId })
    },

    remove(id: number): Promise<IpcResult<void>> {
      return invokeAsResult('sent_emails_remove', { id })
    },

    clearAll(): Promise<IpcResult<void>> {
      return invokeAsResult('sent_emails_clear_all')
    }
  },

  // ============ Settings ============
  settings: {
    get(key: string): Promise<IpcResult<string | undefined>> {
      return invokeAsResult('settings_get', { key })
    },

    set(key: string, value: string): Promise<IpcResult<void>> {
      return invokeAsResult('settings_set', { key, value })
    },

    getAll(): Promise<IpcResult<Record<string, string>>> {
      return invokeAsResult('settings_get_all')
    }
  },

  // ============ App & Updater ============
  app: {
    getVersion(): Promise<IpcResult<string>> {
      return invokeAsResult('app_get_version')
    },

    openExternal(url: string): void {
      // Tauri: use the shell open plugin or invoke a command
      invoke('app_open_external', { url }).catch((err: unknown) => {
        console.error('Failed to open external URL:', err)
      })
    }
  },

  // ============ Backup & Restore ============
  backup: {
    create(): Promise<IpcResult<string>> {
      return invokeAsResult('backup_create')
    },

    restore(): Promise<IpcResult<boolean>> {
      return invokeAsResult('backup_restore')
    }
  },

  // ============ Operation Logs ============
  operationLogs: {
    getRecent(limit?: number): Promise<IpcResult<OperationLog[]>> {
      return invokeAsResult('operation_logs_get_recent', { limit })
    },

    clearAll(): Promise<IpcResult<void>> {
      return invokeAsResult('operation_logs_clear_all')
    }
  },

  // ============ Updater ============
  updater: {
    async check(): Promise<IpcResult<void>> {
      try {
        await lookForUpdates()
        return { success: true, data: undefined }
      } catch (err) {
        return { success: false, error: describeError(err) }
      }
    },

    async download(): Promise<IpcResult<void>> {
      try {
        await downloadUpdate()
        return { success: true, data: undefined }
      } catch (err) {
        emitStatus('error', describeError(err))
        return { success: false, error: describeError(err) }
      }
    },

    async install(): Promise<IpcResult<void>> {
      try {
        await installUpdate()
        return { success: true, data: undefined }
      } catch (err) {
        return { success: false, error: describeError(err) }
      }
    },

    onStatus(callback: (status: UpdateStatus, info?: string) => void): () => void {
      statusListeners.add(callback)
      return () => statusListeners.delete(callback)
    },

    onProgress(callback: (progress: UpdateProgress) => void): () => void {
      progressListeners.add(callback)
      return () => progressListeners.delete(callback)
    }
  }
} as const
