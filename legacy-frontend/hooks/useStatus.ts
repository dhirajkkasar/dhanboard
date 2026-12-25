'use client'
import { useEffect } from 'react'
import { api } from '@/lib/api'
import { InboxFile, MissingStatement, ScheduleStatus } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export interface DataStatus {
  schedule: ScheduleStatus
  waiting: InboxFile[]
  missing: MissingStatement[]
}

const CHANGED = 'data-status-changed'
/** Call after an import, an approval or an undo, so the button in the header shows the new state. */
export const statusChanged = () => window.dispatchEvent(new Event(CHANGED))

/** How fresh the data is, and the statements that need someone. */
export function useStatus() {
  const { data, error, reload } = useQuery<DataStatus | null>(async () => {
    const [schedule, waiting, missing] = await Promise.all([api.inbox.status(), api.inbox.files('waiting'), api.inbox.missing()])
    return { schedule, waiting, missing }
  }, null)
  useEffect(() => {
    window.addEventListener(CHANGED, reload)
    return () => window.removeEventListener(CHANGED, reload)
  }, [reload])
  return { status: data, error }
}
