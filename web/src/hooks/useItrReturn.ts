import { useCallback, useEffect, useRef, useState } from 'react'
import { api } from '@/api/endpoints'
import { ApiError } from '@/api/client'
import { useApi } from '@/hooks/useApi'
import type { ItrDecision, ItrDraft, ItrInput, ItrReturnDetail, ItrReturnPage, ItrReturnSummary, ItrValidation } from '@/api/types'

/** The years a return can be made for. */
export function useItrYears() {
  const { data, ...rest } = useApi(['meta'], (signal) => api.meta(signal), null)
  return { ...rest, data: data?.fiscal_years ?? [] }
}

/** The returns of one person, one per year. */
export const useItrReturns = (memberId: number) =>
  useApi<ItrReturnSummary[]>(['itr', 'returns', memberId], (signal) => api.itr.list(memberId, signal).then((r) => r.returns), [])

const useReadiness = (id: number, version: string) =>
  useApi(['itr', id, 'readiness', version], (signal) => api.itr.readiness(id, signal).catch(() => null), null)     // advice only: never in the way

// The save of a return that was just left; opening one waits for it, so it never shows the figures from before
let leaving: Promise<unknown> = Promise.resolve()

export const useStoredReturn = (id: number) =>
  useApi<ItrReturnPage | null>(['itr', id], (signal) => leaving.then(() => api.itr.get(id, signal)), null, true, true)

export type ItrAction = 'save' | 'prefill' | 'form16' | 'statement' | 'foreign' | 'filed' | 'assemble' | 'generate'

/**
 * One return being worked on. `form` is what is on the screen; whatever reads the stored document (uploads, the draft, the file)
 * saves it first, and leaving the page saves too, so no edit is lost. Remount (key) per return. `onWorkedOut` is told when
 * the return was assembled, which can change its form.
 */
export function useItrReturn(record: ItrReturnDetail, onWorkedOut: () => void) {
  const [stored, setStored] = useState(record)
  const [form, setFormState] = useState<ItrInput>(record.input)
  const [dirty, setDirty] = useState(false)
  const [draft, setDraft] = useState<ItrDraft | null>(null)
  const [found, setFound] = useState<ItrDraft | null>(null)      // the last draft, for the holdings it found: kept through edits
  const [validation, setValidation] = useState<ItrValidation | null>(null)
  const [unsettled, setUnsettled] = useState<string | null>(null)   // why the file needs a second yes
  const [notes, setNotes] = useState<string[]>([])
  const [busy, setBusy] = useState<ItrAction | null>(null)
  const [error, setError] = useState<string | null>(null)
  const readiness = useReadiness(record.id, stored.updated_at)

  useEffect(() => {
    if (!dirty) return
    const warn = (e: BeforeUnloadEvent) => e.preventDefault()
    window.addEventListener('beforeunload', warn)
    return () => window.removeEventListener('beforeunload', warn)
  }, [dirty])

  const unsaved = useRef<ItrInput | null>(null)
  useEffect(() => { unsaved.current = dirty ? form : null }, [dirty, form])
  useEffect(() => () => {
    if (unsaved.current) leaving = api.itr.updateInput(record.id, unsaved.current).catch(() => null)
  }, [record.id])

  const setForm = useCallback((next: ItrInput) => {
    setFormState(next)
    setDirty(true)
    setDraft(null)                // it was worked out from the earlier figures
    setValidation(null)
    setUnsettled(null)
  }, [])

  /** Runs one action at a time; false when it failed and `error` says why. */
  async function run(action: ItrAction, work: () => Promise<void>): Promise<boolean> {
    if (busy) return false
    setBusy(action)
    setError(null)
    try {
      await work()
      return true
    } catch (e) {
      setError((e as Error).message)
      return false
    } finally {
      setBusy(null)
    }
  }

  async function store(input: ItrInput) {
    if (!dirty) return
    const saved = await api.itr.updateInput(record.id, input)
    setStored(saved)
    setFormState(saved.input)
    setDirty(false)
  }

  async function refresh() {
    const detail = await api.itr.getReadable(record.id)
    setStored(detail)
    setFormState(detail.input)
    setDirty(false)
    setDraft(null)
    setValidation(null)
  }

  const save = () => run('save', () => store(form))

  const uploadPrefill = (files: File[]) => run('prefill', async () => {
    await store(form)
    setNotes([])
    const result = await api.itr.uploadPrefill(record.id, files[0])
    await refresh()
    setNotes([`${files[0].name}: read`, ...result.warnings])
  })

  const uploadForm16 = (files: File[]) => run('form16', async () => {
    await store(form)
    setNotes([])
    const result = await api.itr.uploadForm16(record.id, files[0])
    await refresh()
    setNotes([`${files[0].name}: read`, ...result.warnings])
  })

  const uploadStatements = (files: File[]) => run('statement', async () => {
    await store(form)
    const read: string[] = []
    try {
      for (const file of files) {
        const result = await api.itr.uploadTaxStatement(record.id, file)
        read.push(`${file.name}: read`, ...result.warnings)
      }
    } finally {
      setNotes(read)
      await refresh()
    }
  })

  /** A return already filed, of this year or an earlier one: `add` stores it and says what it brought. */
  const uploadFiled = (add: () => Promise<string[]>) => run('filed', async () => {
    await store(form)
    const read = await add()
    await refresh()
    setNotes(read)
  })

  const fillForeign = () => run('foreign', async () => {
    await store(form)
    const result = await api.itr.fillForeignValues(record.id)
    await refresh()
    setNotes(result.warnings)
  })

  /** Saves, works out the return, and checks it against the official form. */
  const assemble = (input: ItrInput = form) => run('assemble', async () => {
    if (dirty || input !== form) {
      const saved = await api.itr.updateInput(record.id, input)
      setStored(saved)
      setFormState(saved.input)
      setDirty(false)
    }
    await workOut()
  })

  async function workOut() {
    setValidation(null)
    setUnsettled(null)
    const result = await api.itr.assemble(record.id)
    setDraft(result)
    setFound(result)
    const detail = await api.itr.getReadable(record.id)
    setStored(detail)
    setFormState(detail.input)
    onWorkedOut()
  }

  /** Decides about one figure that differs from the department's, and works the return out again. */
  const decide = (key: string, decision: ItrDecision) => run('assemble', async () => {
    await store(form)
    await api.itr.settle(record.id, key, decision)
    await workOut()
  })

  const generate = (confirm = false) => run('generate', async () => {
    await store(form)
    setUnsettled(null)
    const check = await api.itr.validate(record.id)
    setValidation(check)
    if (!check.ok) return
    try {
      await api.itr.generate(record.id, confirm)
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'CONFIRMATION_NEEDED')) throw e
      setUnsettled(e.message)
      return
    }
    setStored(await api.itr.getReadable(record.id))
  })

  return {
    // A file made before something was found missing is not offered
    made: stored.status === 'generated' && !dirty && !readiness.data?.missing.length,
    record: stored, form, setForm, dirty, draft, found, validation, unsettled, notes, busy, error, readiness: readiness.data,
    save, uploadPrefill, decide, uploadForm16, uploadStatements, uploadFiled, fillForeign, assemble, generate,
  }
}

export type ItrWork = ReturnType<typeof useItrReturn>
