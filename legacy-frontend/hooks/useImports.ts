'use client'
import { useCallback, useEffect, useState } from 'react'
import { api } from '@/lib/api'
import { ImportBatch, InboxFile, MissingStatement, ScheduleStatus } from '@/types'

/** Everything the Imports page shows, loaded together and reloaded after each action. */
export function useImports() {
  const [status, setStatus] = useState<ScheduleStatus | null>(null)
  const [waiting, setWaiting] = useState<InboxFile[]>([])
  const [recentFiles, setRecentFiles] = useState<InboxFile[]>([])
  const [missing, setMissing] = useState<MissingStatement[]>([])
  const [batches, setBatches] = useState<ImportBatch[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)

  const reload = useCallback(async () => {
    try {
      const [s, files, m, b] = await Promise.all([
        api.inbox.status(), api.inbox.files(), api.inbox.missing(), api.importBatches.list(),
      ])
      setStatus(s)
      setWaiting(files.filter((f) => f.status === 'waiting'))
      setRecentFiles(files.filter((f) => f.status === 'saved' || f.status === 'matched'))
      setMissing(m)
      setBatches(b)
      setError(null)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    reload()
  }, [reload])

  return { status, waiting, recentFiles, missing, batches, loading, error, reload }
}
