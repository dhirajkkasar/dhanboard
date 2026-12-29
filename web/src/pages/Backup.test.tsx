// Backup: choosing a place the server offers, and a copy now.
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { json, openApp, serve, type Served } from '@/test/server'

let served: Served
beforeEach(() => { served = serve() })
afterEach(() => vi.unstubAllGlobals())

const NONE = { place: 'google_drive', configured: false, signed_in: false, message: 'Google Drive is not set up.', folder: 'dhanboard-backup', account: null }
const PLACES = [
  { key: 'icloud', name: 'iCloud Drive', folder: '/made-up/iCloud/Dhanboard backups' },
  { key: 'documents', name: 'Documents, on this computer', folder: '/made-up/Documents/Dhanboard backups' },
]
const chosen = (key: string) => ({ ...NONE, place: 'folder', configured: true, signed_in: true, message: null, folder: '/made-up', places: PLACES, chosen: key })
const sent = (path: string, method: string) => served.calls.filter((c) => c.url.split('?')[0] === path && c.init.method === method)

it('sends the chosen place by name, never a path, then backs up', async () => {
  const user = userEvent.setup()
  let now: object = { ...NONE, places: PLACES }
  served.routes['/api/backup'] = () => json({ ...now, name: 'dhanboard_backup_x.db' })
  served.routes['/api/backup/place'] = () => { now = chosen('icloud'); return json(now) }
  openApp('/imports/backup')
  const icloud = await screen.findByRole('radio', { name: /iCloud Drive/ })
  const button = screen.getByRole('button', { name: 'Back up now' })
  expect(button).toBeDisabled()
  // Google Drive's own settings are not the person's to make: nothing is said about them.
  expect(screen.queryByText('Google Drive is not set up.')).toBeNull()
  await user.click(icloud)
  await waitFor(() => expect(button).toBeEnabled())
  expect(JSON.parse(String(sent('/api/backup/place', 'PUT')[0].init.body))).toEqual({ place: 'icloud' })
  await user.click(button)
  expect(await screen.findByText(/^Backed up to \/made-up/)).toBeInTheDocument()
  expect(sent('/api/backup', 'POST')).toHaveLength(1)
})

it('warns that Documents is on the same computer', async () => {
  served.routes['/api/backup'] = () => json(chosen('documents'))
  openApp('/imports/backup')
  expect(await screen.findByRole('note')).toHaveTextContent('on the same computer')
})

it('says when the place chosen before has gone', async () => {
  served.routes['/api/backup'] = () => json({ ...NONE, places: PLACES, chosen: 'dropbox' })
  openApp('/imports/backup')
  expect(await screen.findByRole('alert')).toHaveTextContent('no longer on this computer')
  expect(screen.getByRole('button', { name: 'Back up now' })).toBeDisabled()
})

it('offers no choice when the server settings name the folder', async () => {
  served.routes['/api/backup'] = () => json({ ...chosen('x'), places: undefined, chosen: undefined })
  openApp('/imports/backup')
  expect(await screen.findByText('/made-up')).toBeInTheDocument()
  expect(screen.queryByRole('radio')).toBeNull()
  expect(screen.getByRole('button', { name: 'Back up now' })).toBeEnabled()
})
